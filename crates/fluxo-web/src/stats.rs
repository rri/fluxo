//! Statistics for Administrators (ST1–ST8): who used fluxo in which hour, in which hours each
//! team's space changed, and each team's members at the end of each day. `/admin/stats` counts
//! from these in UTC or the viewer's time zone (`stats_page.rs`).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use sqlx::SqlitePool;

use crate::{AppState, now};

/// Days without activity after which a user or team has churned.
pub const CHURN_DAYS: i64 = 28;
/// How far back activity is kept: 25 months (the Monthly view's 24, and the month before).
pub const KEEP_MONTHS: i64 = 25;
/// The furthest back the first membership snapshot reaches.
const BACKFILL_DAYS: i64 = 3 * 366;

pub fn day_of(t: i64) -> i64 {
    t.div_euclid(86_400)
}

pub fn hour_of(t: i64) -> i64 {
    t.div_euclid(3_600)
}

/// What the statistics keep in memory: who has been recorded this hour, and a lock so one
/// catch-up runs at a time.
#[derive(Default)]
pub struct Stats {
    seen: Mutex<(i64, HashSet<i64>)>,
    catch_up: tokio::sync::Mutex<()>,
}

/// Records that `user` used fluxo this hour (once an hour per user; the rest are skipped in memory).
pub async fn seen(app: &AppState, user: i64) {
    let h = hour_of(now());
    {
        let mut s = app.stats.seen.lock().expect("stats lock");
        if s.0 != h {
            *s = (h, HashSet::new());
        }
        if !s.1.insert(user) {
            return;
        }
    }
    let r = sqlx::query("INSERT OR IGNORE INTO activity_hours (user_id, hour) VALUES (?, ?)")
        .bind(user)
        .bind(h)
        .execute(&app.db)
        .await;
    if let Err(e) = r {
        tracing::warn!(error = %e, "recording activity");
        app.stats.seen.lock().expect("stats lock").1.remove(&user);
    }
}

/// The first hour still kept: the start of the month `KEEP_MONTHS` before this one, less a day for
/// time zones ahead of UTC.
pub fn keep_from_hour(t: i64) -> i64 {
    let (mut y, mut m, _) = crate::util::civil(t);
    for _ in 0..KEEP_MONTHS {
        if m == 1 {
            y -= 1;
            m = 12;
        } else {
            m -= 1;
        }
    }
    let first = crate::util::day_number(&format!("{y:04}-{m:02}-01")).expect("a real date");
    (first - 1) * 24
}

/// Before the first catch-up: the hours users can be known to have used fluxo, from what they
/// changed, when they signed up, and when their sessions and tokens were last used. (Not in the
/// migration: the one-time teams upgrade renumbers users after migrations run.)
async fn backfill_activity(db: &SqlitePool) -> sqlx::Result<()> {
    // (who, when, from where)
    for (who, at, from) in [
        ("actor_id", "at", "events WHERE actor_id IS NOT NULL"),
        ("actor_id", "at", "team_events WHERE actor_id IS NOT NULL"),
        ("id", "created_at", "users WHERE 1"),
        ("user_id", "last_seen_at", "sessions WHERE stage = 'signed_in' AND user_id IS NOT NULL"),
        ("user_id", "last_used_at", "api_tokens WHERE last_used_at IS NOT NULL"),
    ] {
        sqlx::query(&format!(
            "INSERT OR IGNORE INTO activity_hours (user_id, hour)
             SELECT {who}, {at} / 3600 FROM {from}
             AND {who} IN (SELECT id FROM users WHERE deleted_at IS NULL)"
        ))
        .execute(db)
        .await?;
    }
    Ok(())
}

/// Copies the hours in which teams' spaces changed (their goals, tasks and risks; their members
/// and settings) from `since_hour` on, so they outlast the team.
async fn copy_team_activity(db: &SqlitePool, since_hour: i64) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO team_activity_hours (team_id, hour)
         SELECT n.team_id, e.at / 3600 FROM events e JOIN nodes n ON n.id = e.node_id
         WHERE n.team_id IS NOT NULL AND e.at >= ?1 * 3600
         UNION SELECT team_id, at / 3600 FROM team_events WHERE at >= ?1 * 3600",
    )
    .bind(since_hour)
    .execute(db)
    .await?;
    Ok(())
}

/// Each team's members at the end of UTC day `d`.
pub async fn snapshot_teams(db: &SqlitePool, d: i64) -> sqlx::Result<()> {
    let end = (d + 1) * 86_400;
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM team_days WHERE day = ?").bind(d).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO team_days (day, team_id, created_at, members)
         SELECT ?1, t.id, t.created_at, (SELECT COUNT(*) FROM team_members m JOIN users u ON u.id = m.user_id
             WHERE m.team_id = t.id AND m.joined_at < ?2 AND (u.deleted_at IS NULL OR u.deleted_at >= ?2))
         FROM teams t WHERE t.created_at < ?2",
    )
    .bind(d)
    .bind(end)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// Brings the statistics up to date: on the first run fills in the past; copies new team
/// activity; snapshots team members for every UTC day that has ended and isn't yet; forgets
/// activity older than [`KEEP_MONTHS`]. Returns the days snapshotted.
pub async fn catch_up(app: &AppState) -> sqlx::Result<usize> {
    let _one = app.stats.catch_up.lock().await;
    let db = &app.db;
    let last: Option<i64> = sqlx::query_scalar("SELECT MAX(day) FROM team_days").fetch_one(db).await?;
    let since: Option<i64> = sqlx::query_scalar("SELECT MAX(hour) FROM team_activity_hours").fetch_one(db).await?;
    let backfilled: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM stats_marks WHERE name = 'backfilled')").fetch_one(db).await?;
    if !backfilled {
        backfill_activity(db).await?;
        sqlx::query("INSERT INTO stats_marks (name, at) VALUES ('backfilled', ?)").bind(now()).execute(db).await?;
    }
    copy_team_activity(db, since.map_or(0, |h| h - 1)).await?;

    let yesterday = day_of(now()) - 1;
    let from = match last {
        Some(l) => l + 1,
        None => {
            let oldest: Option<i64> = sqlx::query_scalar("SELECT MIN(created_at) FROM teams").fetch_one(db).await?;
            oldest.map_or(yesterday + 1, |t| day_of(t).max(yesterday - BACKFILL_DAYS))
        }
    };
    let mut n = 0;
    for d in from..=yesterday {
        snapshot_teams(db, d).await?;
        n += 1;
    }
    let keep = keep_from_hour(now());
    sqlx::query("DELETE FROM activity_hours WHERE hour < ?").bind(keep).execute(db).await?;
    sqlx::query("DELETE FROM team_activity_hours WHERE hour < ?").bind(keep).execute(db).await?;
    Ok(n)
}

/// Every ten minutes, bring the statistics up to date.
pub fn spawn(app: Arc<AppState>) {
    tokio::spawn(async move {
        loop {
            if let Err(e) = catch_up(&app).await {
                tracing::warn!(error = %e, "statistics catch-up failed");
            }
            tokio::time::sleep(std::time::Duration::from_secs(600)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_hours_are_utc() {
        assert_eq!((day_of(0), day_of(86_399), day_of(86_400), day_of(-1)), (0, 0, 1, -1));
        assert_eq!((hour_of(3_599), hour_of(3_600)), (0, 1));
    }

    #[test]
    fn activity_is_kept_for_25_whole_months() {
        let t = crate::util::day_number("2026-12-03").unwrap() * 86_400;
        assert_eq!(keep_from_hour(t), (crate::util::day_number("2024-11-01").unwrap() - 1) * 24);
    }
}

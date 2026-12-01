//! Teams (docs/teams.md): creating them, members and invitation links, leaving and removal (and a
//! team ending), hierarchies and their proposals, policies, sharing goals between teams, claiming
//! items without an owner, and moving Personal goals into a team.
//!
//! Every team page and action needs membership of that team. Teams you're not in are never shown
//! except by name, in your trees, where their policies allow (P3).

use std::collections::{HashMap, HashSet, VecDeque};

use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use axum_extra::extract::cookie::CookieJar;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fluxo_core::teams::{Forest, Policy, Relation, Team as CoreTeam};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::people::Waiting;
use crate::store::{self, Id, Space, World, json_ids};
use crate::updates::Line;
use crate::util::{ago, date, fresh_id};
use crate::views::Option_;
use crate::{AppState, Ctx, Result, Shared, forbidden, initials, now, page, require_user};

/// Invitation links last this long (T15).
pub const INVITE_DAYS: i64 = 14;
pub const NAME_MAX: usize = 60;

// ---------------------------------------------------------------- loading

/// The teams `user` is a member of.
pub async fn mine(db: &SqlitePool, user: Id) -> Result<HashSet<Id>> {
    Ok(sqlx::query_scalar!("SELECT team_id FROM team_members WHERE user_id = ?", user)
        .fetch_all(db)
        .await?
        .into_iter()
        .collect())
}

pub async fn is_member(db: &SqlitePool, team: Id, user: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!("SELECT COUNT(*) FROM team_members WHERE team_id = ? AND user_id = ?", team, user)
        .fetch_one(db)
        .await?
        > 0)
}

/// The whole trees containing `seeds`, and nothing else.
pub async fn forest(db: &SqlitePool, seeds: &HashSet<Id>) -> Result<Forest> {
    if seeds.is_empty() {
        return Ok(Forest::default());
    }
    let seeds = json_ids(seeds);
    let rows = sqlx::query!(
        r#"WITH RECURSIVE
             up(id) AS (SELECT value FROM json_each(?)
                        UNION SELECT t.parent_id FROM teams t JOIN up ON t.id = up.id WHERE t.parent_id IS NOT NULL),
             down(id) AS (SELECT t.id FROM teams t WHERE t.id IN (SELECT id FROM up) AND t.parent_id IS NULL
                          UNION SELECT t.id FROM teams t JOIN down ON t.parent_id = down.id)
           SELECT id AS "id!", name, parent_id, share_in, share_in_accept, share_out, name_visible,
                  ceil_share_in, ceil_share_out, ceil_names, inherit_rows, inherit_accept
           FROM teams WHERE id IN (SELECT id FROM down)"#,
        seeds
    )
    .fetch_all(db)
    .await?;
    Ok(Forest::new(rows.into_iter().map(|r| CoreTeam {
        id: r.id,
        name: r.name,
        parent: r.parent_id,
        policy: Policy {
            share_in: r.share_in,
            share_in_accept: r.share_in_accept != 0,
            share_out: r.share_out,
            name_visible: r.name_visible,
            ceil_share_in: r.ceil_share_in != 0,
            ceil_share_out: r.ceil_share_out != 0,
            ceil_names: r.ceil_names != 0,
            inherit_rows: r.inherit_rows,
            inherit_accept: r.inherit_accept != 0,
        },
    })))
}

/// Members of `team`, by username.
pub async fn members(db: &SqlitePool, team: Id) -> Result<Vec<(Id, String)>> {
    Ok(sqlx::query!(
        r#"SELECT u.id AS "id!", u.username FROM team_members m JOIN users u ON u.id = m.user_id
           WHERE m.team_id = ? ORDER BY u.username"#,
        team
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| (r.id, r.username))
    .collect())
}

/// A team's name, for its members and for messages about it.
pub async fn name_of(db: &SqlitePool, team: Id) -> Result<Option<String>> {
    Ok(sqlx::query_scalar!("SELECT name FROM teams WHERE id = ?", team).fetch_optional(db).await?)
}

fn clean_name(s: &str) -> std::result::Result<String, &'static str> {
    let n = crate::views::clean(s, false);
    let len = n.chars().count();
    if len == 0 || len > NAME_MAX { Err("name") } else { Ok(n) }
}

/// Is `name` already used beside where a team would sit: among `parent`'s children, or for a team
/// with no parent, among `user`'s own teams that have no parent (T26)?
async fn name_taken(db: &SqlitePool, parent: Option<Id>, name: &str, except: Id, user: Id) -> Result<bool> {
    let names: Vec<(Id, String)> = match parent {
        Some(p) => sqlx::query!(r#"SELECT id AS "id!", name FROM teams WHERE parent_id = ?"#, p)
            .fetch_all(db)
            .await?
            .into_iter()
            .map(|r| (r.id, r.name))
            .collect(),
        None => sqlx::query!(
            r#"SELECT t.id AS "id!", t.name FROM teams t JOIN team_members m ON m.team_id = t.id
               WHERE m.user_id = ? AND t.parent_id IS NULL"#,
            user
        )
        .fetch_all(db)
        .await?
        .into_iter()
        .map(|r| (r.id, r.name))
        .collect(),
    };
    let lower = name.to_lowercase();
    Ok(names.iter().any(|(id, n)| *id != except && n.to_lowercase() == lower))
}

// ---------------------------------------------------------------- team events (P7)

async fn team_event<'c, E: sqlx::Executor<'c, Database = sqlx::Sqlite>>(
    db: E,
    team: Id,
    actor: Option<Id>,
    about: Option<Id>,
    kind: &str,
    detail: Value,
) -> Result<()> {
    let (t, detail) = (now(), detail.to_string());
    sqlx::query!(
        "INSERT INTO team_events (team_id, actor_id, about_user, kind, detail, at) VALUES (?, ?, ?, ?, ?, ?)",
        team,
        actor,
        about,
        kind,
        detail,
        t
    )
    .execute(db)
    .await?;
    Ok(())
}

pub struct TeamEvent {
    pub team: Id,
    pub team_name: String,
    pub member: bool,
    pub actor: Option<Id>,
    pub about: Option<Id>,
    pub kind: String,
    pub detail: Value,
    pub at: i64,
}

/// Team Updates for `user` from the last 90 days, newest first: events of their teams (not their
/// own doing), and their own removal from a team.
pub async fn updates_for(db: &SqlitePool, user: Id) -> Result<Vec<TeamEvent>> {
    let since = now() - crate::updates::KEEP_DAYS * 86_400;
    let rows = sqlx::query!(
        r#"SELECT e.team_id, t.name, e.actor_id, e.about_user, e.kind, e.detail, e.at,
                  EXISTS (SELECT 1 FROM team_members m WHERE m.team_id = e.team_id AND m.user_id = ?) AS "member!: bool"
           FROM team_events e JOIN teams t ON t.id = e.team_id
           WHERE e.at >= ? AND e.kind != 'share_offered'
             AND ((e.team_id IN (SELECT team_id FROM team_members WHERE user_id = ?) AND e.actor_id IS NOT ?)
                  OR (e.about_user = ? AND e.kind = 'removed'))
           ORDER BY e.id DESC"#,
        user,
        since,
        user,
        user,
        user
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| TeamEvent {
            team: r.team_id,
            team_name: r.name,
            member: r.member,
            actor: r.actor_id,
            about: r.about_user,
            kind: r.kind,
            detail: serde_json::from_str(&r.detail).unwrap_or(Value::Null),
            at: r.at,
        })
        .collect())
}

/// A team Update as a line on Focus.
pub fn describe(e: &TeamEvent, names: &HashMap<Id, String>, me: Id, read: i64) -> Line {
    let who = |u: Option<Id>| match u {
        Some(u) if u == me => "You".to_string(),
        Some(u) => names.get(&u).cloned().unwrap_or_else(|| "Someone".into()),
        None => "fluxo".into(),
    };
    let s = |k: &str| e.detail[k].as_str().unwrap_or("").to_string();
    let actor = who(e.actor);
    let (team, href) = (e.team_name.clone(), if e.member { format!("/teams/{}", e.team) } else { String::new() });
    let goal_href = e.detail["goal_id"].as_i64().map(|g| format!("/goals/{g}")).unwrap_or_default();
    let (before, subject, href, after, context) = match e.kind.as_str() {
        "joined" => (format!("{actor} joined"), team, href, String::new(), String::new()),
        "left" => (format!("{actor} left"), team, href, String::new(), String::new()),
        "removed" if e.about == Some(me) => {
            (format!("{actor} removed you from"), team, String::new(), String::new(), String::new())
        }
        "removed" => (format!("{actor} removed {} from", who(e.about)), team, href, String::new(), String::new()),
        "unowned" => (
            format!("{} item{} in", e.detail["count"], if e.detail["count"] == 1 { "" } else { "s" }),
            team,
            href,
            " no longer have an owner".into(),
            "Claim them on the team page.".into(),
        ),
        "share_offered" => (
            format!("{} offered to share", s("from")),
            s("goal"),
            String::new(),
            format!(" with {team}"),
            "Waiting for a member to accept it on the team page.".into(),
        ),
        "share_active" => {
            (format!("{} shared", s("from")), s("goal"), goal_href, format!(" with {team}"), String::new())
        }
        "share_accepted" => (format!("{} accepted", s("to")), s("goal"), goal_href, " as shared".into(), String::new()),
        "share_declined" => {
            (format!("{} declined", s("to")), s("goal"), String::new(), " as shared".into(), String::new())
        }
        "share_ended" => (
            "Sharing ended for".into(),
            s("goal"),
            String::new(),
            format!(" between {} and {}", s("from"), s("to")),
            match s("why").as_str() {
                "policy" => "A team policy or the hierarchy no longer allows it.".into(),
                "ended" => "One of the teams ended.".into(),
                _ => String::new(),
            },
        ),
        "moved" => match e.detail["parent"].as_str() {
            Some(p) => (String::new(), team, href, format!(" now sits under {p}"), String::new()),
            None => (String::new(), team, href, " no longer has a parent".into(), String::new()),
        },
        "parent_ended" => (
            format!("{} ended, so", s("parent")),
            team,
            href,
            match e.detail["now"].as_str() {
                Some(p) => format!(" now sits under {p}"),
                None => " no longer has a parent".into(),
            },
            String::new(),
        ),
        "renamed" => (format!("{actor} renamed {} to", s("from")), team, href, String::new(), String::new()),
        "policy_changed" => (format!("{actor} changed the policy of"), team, href, String::new(), String::new()),
        "inherited_changed" => {
            (format!("{} changed the policy that", s("above")), team, href, " inherits".into(), String::new())
        }
        "ceiling_changed" => {
            (format!("{} changed limits that apply to", s("above")), team, href, String::new(), String::new())
        }
        k => (format!("{actor}: {k} in"), team, href, String::new(), String::new()),
    };
    Line {
        at: e.at,
        before,
        subject,
        href,
        after,
        context,
        why: Vec::new(),
        when: ago(e.at, now()).replace("Active now", "just now").replace(" ago", ""),
        unread: e.at > read,
    }
}

// ---------------------------------------------------------------- waiting on you

/// Shares offered to `user`'s teams, and hierarchy proposals they can approve.
pub async fn waiting(db: &SqlitePool, user: Id) -> Result<Vec<Waiting>> {
    let mut out = Vec::new();
    for r in sqlx::query!(
        r#"SELECT s.id AS "id!", s.to_team, f.name AS from_name, t.name AS to_name, n.title
           FROM shares s JOIN teams f ON f.id = s.from_team JOIN teams t ON t.id = s.to_team JOIN nodes n ON n.id = s.node_id
           WHERE s.status = 'pending' AND s.to_team IN (SELECT team_id FROM team_members WHERE user_id = ?)
           ORDER BY s.created_at DESC"#,
        user
    )
    .fetch_all(db)
    .await?
    {
        out.push(Waiting {
            href: format!("/teams/{}#shares-h", r.to_team),
            initials: initials(&r.from_name),
            who: r.from_name,
            text: format!("wants to share with {}:", r.to_name),
            subject: r.title,
        });
    }
    for m in pending_moves_for(db, user).await? {
        out.push(Waiting {
            href: format!("/teams/{}#hierarchy-h", m.approve_in),
            initials: initials(&m.proposer),
            who: m.proposer,
            text: m.text,
            subject: String::new(),
        });
    }
    Ok(out)
}

pub async fn waiting_count(db: &SqlitePool, user: Id) -> Result<i64> {
    Ok(waiting(db, user).await?.len() as i64)
}

struct PendingMove {
    proposer: String,
    /// Where the person can approve it (a team page).
    approve_in: Id,
    text: String,
}

/// Pending proposals `user` can still approve: as another member of the moving team, or of the
/// new parent.
async fn pending_moves_for(db: &SqlitePool, user: Id) -> Result<Vec<PendingMove>> {
    let rows = sqlx::query!(
        r#"SELECT m.team_id, m.new_parent_id, u.username, m.team_ok_by, t.name AS team_name, p.name AS "parent_name?"
           FROM team_moves m JOIN users u ON u.id = m.proposed_by JOIN teams t ON t.id = m.team_id
           LEFT JOIN teams p ON p.id = m.new_parent_id
           WHERE m.status = 'pending' AND m.proposed_by != ?
             AND ((m.team_ok_by IS NULL AND m.team_id IN (SELECT team_id FROM team_members WHERE user_id = ?))
               OR (m.new_parent_id IS NOT NULL AND m.parent_ok_by IS NULL
                   AND m.new_parent_id IN (SELECT team_id FROM team_members WHERE user_id = ?)))"#,
        user,
        user,
        user
    )
    .fetch_all(db)
    .await?;
    let mine = mine(db, user).await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let approve_in = if r.team_ok_by.is_none() && mine.contains(&r.team_id) {
                r.team_id
            } else {
                r.new_parent_id.unwrap_or(r.team_id)
            };
            let text = match &r.parent_name {
                Some(p) => format!("proposes putting {} under {p}", r.team_name),
                None => format!("proposes that {} leaves its parent", r.team_name),
            };
            PendingMove { proposer: r.username, approve_in, text }
        })
        .collect())
}

// ---------------------------------------------------------------- keeping roles and shares valid

/// Remove roles that no longer fit their space, in the spaces of `teams`: anyone who isn't a
/// member loses their roles there, except Watchers of goals shared with a team they're in.
/// Pending ownership offers to non-members are cancelled.
pub async fn reconcile_roles(db: &SqlitePool, teams: &[Id]) -> Result<()> {
    for &team in teams {
        let members: HashSet<Id> = members(db, team).await?.into_iter().map(|(id, _)| id).collect();
        let rows = sqlx::query!(
            "SELECT m.node_id, m.user_id, m.role, m.status FROM memberships m JOIN nodes n ON n.id = m.node_id
             WHERE n.team_id = ?",
            team
        )
        .fetch_all(db)
        .await?;
        let outsiders: Vec<_> = rows.into_iter().filter(|r| !members.contains(&r.user_id)).collect();
        if !outsiders.is_empty() {
            let world = World::load_space(db, Space::Team(team)).await?;
            // Shares of this team's goals: node → members of the teams it's shared with.
            let mut shared: HashMap<Id, HashSet<Id>> = HashMap::new();
            for r in sqlx::query!(
                "SELECT s.node_id, m.user_id FROM shares s JOIN team_members m ON m.team_id = s.to_team
                 WHERE s.from_team = ? AND s.status = 'active'",
                team
            )
            .fetch_all(db)
            .await?
            {
                shared.entry(r.node_id).or_default().insert(r.user_id);
            }
            let reaches = |node: Id, user: Id| {
                let mut seen = HashSet::from([node]);
                let mut queue = VecDeque::from([node]);
                while let Some(i) = queue.pop_front() {
                    if shared.get(&i).is_some_and(|u| u.contains(&user)) {
                        return true;
                    }
                    for p in world.parents.get(&i).into_iter().flatten() {
                        if seen.insert(*p) {
                            queue.push_back(*p);
                        }
                    }
                }
                false
            };
            for r in outsiders {
                let keep = r.role == "watcher" && r.status == "active" && reaches(r.node_id, r.user_id);
                if !keep {
                    sqlx::query!("DELETE FROM memberships WHERE node_id = ? AND user_id = ?", r.node_id, r.user_id)
                        .execute(db)
                        .await?;
                }
            }
        }
        let t = now();
        let mine = json_ids(&members);
        sqlx::query!(
            "UPDATE transfers SET status = 'cancelled', resolved_at = ?
             WHERE status = 'pending' AND to_user NOT IN (SELECT value FROM json_each(?))
               AND node_id IN (SELECT id FROM nodes WHERE team_id = ?)",
            t,
            mine,
            team
        )
        .execute(db)
        .await?;
    }
    Ok(())
}

/// End every share in the trees of `seeds` that the hierarchy and policies no longer allow (T12),
/// telling both teams, then tidy the roles that relied on them.
pub async fn reconcile_shares(db: &SqlitePool, seeds: &HashSet<Id>) -> Result<()> {
    let f = forest(db, seeds).await?;
    let all = json_ids(f.teams.keys());
    let rows = sqlx::query!(
        r#"SELECT s.id AS "id!", s.from_team, s.to_team, n.title, n.id AS "node_id!" FROM shares s JOIN nodes n ON n.id = s.node_id
           WHERE s.from_team IN (SELECT value FROM json_each(?)) OR s.to_team IN (SELECT value FROM json_each(?))"#,
        all,
        all
    )
    .fetch_all(db)
    .await?;
    let mut touched = Vec::new();
    for r in rows {
        if f.teams.contains_key(&r.from_team) && f.teams.contains_key(&r.to_team) && f.may_share(r.from_team, r.to_team)
        {
            continue;
        }
        sqlx::query!("DELETE FROM shares WHERE id = ?", r.id).execute(db).await?;
        let (from, to) =
            (name_of(db, r.from_team).await?.unwrap_or_default(), name_of(db, r.to_team).await?.unwrap_or_default());
        let detail = json!({ "goal": r.title, "goal_id": r.node_id, "from": from, "to": to, "why": "policy" });
        team_event(db, r.from_team, None, None, "share_ended", detail.clone()).await?;
        team_event(db, r.to_team, None, None, "share_ended", detail).await?;
        touched.push(r.from_team);
    }
    touched.sort_unstable();
    touched.dedup();
    reconcile_roles(db, &touched).await
}

// ---------------------------------------------------------------- leaving, removal, the end of a team

pub enum Left {
    NotMember,
    /// The only member: leaving ends the team, which needs its own confirmation.
    Last,
    Done,
}

/// `who` leaves `team` (on their own, or removed by `actor`). Their items stay in the team: each
/// passes to the nearest remaining owner above it, or is left without an owner for any member to
/// claim (T13). Their roles there end. Never ends the team; see [`end_team`].
pub async fn leave(app: &AppState, team: Id, who: Id, actor: Id) -> Result<Left> {
    let db = &app.db;
    let t = now();
    let mut tx = db.begin().await?;
    // One statement, so two members removing each other at once can't leave the team empty (P10).
    let gone = sqlx::query!(
        "DELETE FROM team_members WHERE team_id = ? AND user_id = ?
           AND (SELECT COUNT(*) FROM team_members WHERE team_id = ?) > 1",
        team,
        who,
        team
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if gone == 0 {
        let member =
            sqlx::query_scalar!("SELECT COUNT(*) FROM team_members WHERE team_id = ? AND user_id = ?", team, who)
                .fetch_one(&mut *tx)
                .await?;
        return Ok(if member > 0 { Left::Last } else { Left::NotMember });
    }
    let remaining: HashSet<Id> = sqlx::query_scalar!("SELECT user_id FROM team_members WHERE team_id = ?", team)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
    // Hand their items over.
    let owners: HashMap<Id, Option<Id>> =
        sqlx::query!(r#"SELECT id AS "id!", owner_id FROM nodes WHERE team_id = ?"#, team)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|r| (r.id, r.owner_id))
            .collect();
    let mut parents: HashMap<Id, Vec<Id>> = HashMap::new();
    for r in sqlx::query!(
        "SELECT l.child_id, l.parent_id FROM node_parents l JOIN nodes n ON n.id = l.child_id WHERE n.team_id = ?",
        team
    )
    .fetch_all(&mut *tx)
    .await?
    {
        parents.entry(r.child_id).or_default().push(r.parent_id);
    }
    let mut owned: Vec<Id> = owners.iter().filter(|(_, o)| **o == Some(who)).map(|(id, _)| *id).collect();
    owned.sort_unstable();
    let mut unowned = 0;
    let mut changes = Vec::new();
    for id in owned {
        let mut seen = HashSet::from([id]);
        let mut queue: VecDeque<Id> = parents.get(&id).cloned().unwrap_or_default().into();
        let mut heir = None;
        while let Some(p) = queue.pop_front() {
            if !seen.insert(p) {
                continue;
            }
            if let Some(Some(o)) = owners.get(&p)
                && *o != who
                && remaining.contains(o)
            {
                heir = Some(*o);
                break;
            }
            queue.extend(parents.get(&p).into_iter().flatten());
        }
        match heir {
            Some(h) => {
                sqlx::query!("UPDATE nodes SET owner_id = ? WHERE id = ?", h, id).execute(&mut *tx).await?;
            }
            None => {
                sqlx::query!(
                    "UPDATE nodes SET owner_id = NULL, previous_owner_id = ?, unowned_since = ? WHERE id = ?",
                    who,
                    t,
                    id
                )
                .execute(&mut *tx)
                .await?;
                unowned += 1;
            }
        }
        changes.push((id, heir));
    }
    sqlx::query!(
        "DELETE FROM memberships WHERE user_id = ? AND node_id IN (SELECT id FROM nodes WHERE team_id = ?)",
        who,
        team
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE transfers SET status = 'cancelled', resolved_at = ?
         WHERE status = 'pending' AND (from_user = ? OR to_user = ?) AND node_id IN (SELECT id FROM nodes WHERE team_id = ?)",
        t,
        who,
        who,
        team
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE team_moves SET status = 'cancelled', resolved_at = ?
         WHERE status = 'pending' AND proposed_by = ? AND (team_id = ? OR new_parent_id = ?)",
        t,
        who,
        team,
        team
    )
    .execute(&mut *tx)
    .await?;
    if who == actor {
        team_event(&mut *tx, team, Some(who), None, "left", json!({})).await?;
    } else {
        team_event(&mut *tx, team, Some(actor), Some(who), "removed", json!({})).await?;
    }
    if unowned > 0 {
        team_event(&mut *tx, team, None, None, "unowned", json!({ "count": unowned })).await?;
    }
    tx.commit().await?;
    for (id, heir) in changes {
        match heir {
            Some(h) => {
                store::record(db, id, who, "owner_changed", json!({ "from": who, "to": h, "how": "left_team" })).await?
            }
            None => store::record(db, id, who, "owner_left", json!({})).await?,
        }
    }
    // Their roles in this team's space are gone; so are their Watches on goals other teams shared
    // with this one.
    let mut spaces = vec![team];
    spaces.extend(
        sqlx::query_scalar!("SELECT DISTINCT from_team FROM shares WHERE to_team = ?", team).fetch_all(db).await?,
    );
    reconcile_roles(db, &spaces).await?;
    Ok(Left::Done)
}

/// The last member is leaving: the team ends (T14). Its goals and tasks are deleted at once; shares
/// to and from it end; teams beneath it move up to its parent (or become roots). Nothing happens
/// unless `actor` is still its only member when it's carried out (someone may have just joined).
pub async fn end_team(app: &AppState, team: Id, actor: Id) -> Result<bool> {
    let db = &app.db;
    let Some(row) = sqlx::query!("SELECT name, parent_id FROM teams WHERE id = ?", team).fetch_optional(db).await?
    else {
        return Ok(false);
    };
    let parent_name = match row.parent_id {
        Some(p) => name_of(db, p).await?,
        None => None,
    };
    let shares = sqlx::query!(
        r#"SELECT s.from_team, s.to_team, n.title, n.id AS "node_id!" FROM shares s JOIN nodes n ON n.id = s.node_id
           WHERE s.from_team = ? OR s.to_team = ?"#,
        team,
        team
    )
    .fetch_all(db)
    .await?;
    let mut watchers_in = Vec::new();
    let mut notices = Vec::new();
    for s in &shares {
        let other = if s.from_team == team { s.to_team } else { s.from_team };
        let (from, to) =
            (name_of(db, s.from_team).await?.unwrap_or_default(), name_of(db, s.to_team).await?.unwrap_or_default());
        notices.push((other, json!({ "goal": s.title, "goal_id": s.node_id, "from": from, "to": to, "why": "ended" })));
        if s.to_team == team {
            watchers_in.push(s.from_team);
        }
    }
    let children: Vec<(Id, String)> = sqlx::query!(r#"SELECT id AS "id!", name FROM teams WHERE parent_id = ?"#, team)
        .fetch_all(db)
        .await?
        .into_iter()
        .map(|r| (r.id, r.name))
        .collect();
    let before = forest(db, &HashSet::from([team])).await?;
    let mut tx = db.begin().await?;
    // Still only the one leaving? Checked inside the transaction that deletes, so a join that
    // lands first stops it.
    let others =
        sqlx::query_scalar!("SELECT COUNT(*) FROM team_members WHERE team_id = ? AND user_id != ?", team, actor)
            .fetch_one(&mut *tx)
            .await?;
    let still = sqlx::query_scalar!("SELECT COUNT(*) FROM team_members WHERE team_id = ? AND user_id = ?", team, actor)
        .fetch_one(&mut *tx)
        .await?;
    if others > 0 || still != 1 {
        return Ok(false);
    }
    // Tell the other side of every share.
    for (other, detail) in notices {
        team_event(&mut *tx, other, None, None, "share_ended", detail).await?;
    }
    // Children move up. Names stay unique beside their new siblings: a clash gets " (2)", " (3)"…
    let mut taken: HashSet<String> = match row.parent_id {
        Some(p) => sqlx::query_scalar!("SELECT name FROM teams WHERE parent_id = ? AND id != ?", p, team)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|n| n.to_lowercase())
            .collect(),
        None => HashSet::new(),
    };
    for (child, name) in &children {
        if row.parent_id.is_none() {
            // Becoming a team with no parent: it keeps the policy it had (inherited rows fixed).
            keep_inherited(&mut *tx, &before, *child).await?;
        }
        let mut new_name = name.clone();
        let mut n = 2;
        while row.parent_id.is_some() && taken.contains(&new_name.to_lowercase()) {
            new_name = format!("{name} ({n})");
            n += 1;
        }
        taken.insert(new_name.to_lowercase());
        sqlx::query!("UPDATE teams SET parent_id = ?, name = ? WHERE id = ?", row.parent_id, new_name, child)
            .execute(&mut *tx)
            .await?;
        team_event(&mut *tx, *child, None, None, "parent_ended", json!({ "parent": row.name, "now": parent_name }))
            .await?;
    }
    // Everything in the team's space goes, in one statement (links, risks, history and roles go
    // with their items).
    sqlx::query!("DELETE FROM nodes WHERE team_id = ?", team).execute(&mut *tx).await?;
    sqlx::query!("DELETE FROM teams WHERE id = ?", team).execute(&mut *tx).await?;
    tx.commit().await?;
    app.forecasts.lock().expect("forecast cache lock").remove(&Space::Team(team));
    app.rechecks.lock().expect("recheck cache lock").remove(&Space::Team(team));
    tracing::info!(team, by = actor, "team ended with its last member");
    let seeds: HashSet<Id> = children.iter().map(|(c, _)| *c).chain(row.parent_id).collect();
    reconcile_shares(db, &seeds).await?;
    reconcile_roles(db, &watchers_in).await?;
    Ok(true)
}

// ---------------------------------------------------------------- the Teams page

pub struct OutlineRow {
    pub id: Id,
    pub name: String,
    pub depth: usize,
    pub member: bool,
    pub members: i64,
}

#[derive(Template)]
#[template(path = "teams.html")]
struct TeamsPage<'a> {
    theme: &'a str,
    focus_count: usize,
    nav: &'a str,
    csrf: &'a str,
    username: &'a str,
    initials: String,
    outline: Vec<OutlineRow>,
    parents: Vec<Option_>,
    error: Option<&'static str>,
    name: String,
}

#[derive(Deserialize)]
pub struct TeamsQuery {
    error: Option<String>,
    parent: Option<Id>,
}

fn error_text(key: Option<&str>) -> Option<&'static str> {
    Some(match key? {
        "name" => "Give the team a name of up to 60 characters.",
        "taken" => "A team beside it already has that name. Choose another.",
        "loop" => "A team can't sit beneath itself or a team beneath it.",
        "last" => "You’re the only member. Use “Leave and end the team”.",
        "confirm" => "Type the team’s name exactly to confirm.",
        "share" => "That goal can’t be shared with that team.",
        "move" => "That move isn’t possible.",
        "pending" => "There’s already a proposal waiting for this team.",
        "crossing" => "Remove its links to your other Personal work first.",
        "link" => "That invitation link can’t be used.",
        _ => return None,
    })
}

fn done_text(key: Option<&str>) -> Option<&'static str> {
    Some(match key? {
        "created" => "Team created. Make an invitation link to add people.",
        "proposed" => "Proposed. Waiting for approval.",
        "moved" => "Moved.",
        "policy" => "Saved.",
        "shared" => "Shared.",
        "offered" => "Offered. It’s shared once they accept.",
        "claimed" => "It’s yours now.",
        "joined" => "You’re a member now.",
        "renamed" => "Renamed.",
        _ => return None,
    })
}

async fn my_team_options(db: &SqlitePool, user: Id, selected: Option<Id>) -> Result<Vec<Option_>> {
    let mine = mine(db, user).await?;
    let f = forest(db, &mine).await?;
    let mut v: Vec<Option_> = mine
        .iter()
        .filter(|t| f.teams.contains_key(t))
        .map(|t| Option_ { value: *t, label: f.path(*t, &mine), selected: Some(*t) == selected })
        .collect();
    v.sort_by_key(|o| o.label.to_lowercase());
    Ok(v)
}

pub async fn index(State(app): State<Shared>, jar: CookieJar, Query(q): Query<TeamsQuery>) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    render_index(&app, &ctx, error_text(q.error.as_deref()), String::new(), q.parent).await
}

async fn render_index(
    app: &AppState,
    ctx: &Ctx,
    error: Option<&'static str>,
    name: String,
    parent: Option<Id>,
) -> Result<Response> {
    let mine = mine(&app.db, ctx.user_id).await?;
    let f = forest(&app.db, &mine).await?;
    let counts: HashMap<Id, i64> = sqlx::query!(
        r#"SELECT team_id, COUNT(*) AS "n!: i64" FROM team_members
           WHERE team_id IN (SELECT team_id FROM team_members WHERE user_id = ?) GROUP BY team_id"#,
        ctx.user_id
    )
    .fetch_all(&app.db)
    .await?
    .into_iter()
    .map(|r| (r.team_id, r.n))
    .collect();
    let outline = f
        .visible_outline(&mine)
        .into_iter()
        .map(|(id, depth)| OutlineRow {
            id,
            name: f.teams[&id].name.clone(),
            depth,
            member: mine.contains(&id),
            members: counts.get(&id).copied().unwrap_or(0),
        })
        .collect();
    page(TeamsPage {
        focus_count: crate::updates::badge(&app.db, ctx.user_id).await?,
        theme: &ctx.theme,
        nav: "teams",
        csrf: &ctx.session.csrf_token,
        username: &ctx.username,
        initials: initials(&ctx.username),
        outline,
        parents: my_team_options(&app.db, ctx.user_id, parent).await?,
        error,
        name,
    })
}

#[derive(Deserialize)]
pub struct NewTeamForm {
    csrf: String,
    name: String,
    #[serde(default)]
    parent: String,
}

pub async fn create(State(app): State<Shared>, jar: CookieJar, Form(f): Form<NewTeamForm>) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    if !ctx.csrf_ok(&f.csrf) {
        return Ok(forbidden());
    }
    let parent: Option<Id> = match f.parent.trim() {
        "" => None,
        p => match p.parse::<Id>() {
            Ok(p) if is_member(&app.db, p, ctx.user_id).await? => Some(p),
            _ => return Ok(forbidden()),
        },
    };
    let name = match clean_name(&f.name) {
        Ok(n) => n,
        Err(e) => return render_index(&app, &ctx, error_text(Some(e)), f.name.clone(), parent).await,
    };
    if name_taken(&app.db, parent, &name, 0, ctx.user_id).await? {
        return render_index(&app, &ctx, error_text(Some("taken")), name, parent).await;
    }
    let (id, t) = (fresh_id(), now());
    let mut tx = app.db.begin().await?;
    // A team made beneath another starts by inheriting its whole policy.
    let (rows, accept) = if parent.is_some() { (fluxo_core::teams::WHOLE_TREE, 1) } else { (0, 0) };
    sqlx::query!(
        "INSERT INTO teams (id, name, parent_id, created_by, created_at, inherit_rows, inherit_accept)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
        id,
        name,
        parent,
        ctx.user_id,
        t,
        rows,
        accept
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("INSERT INTO team_members (team_id, user_id, joined_at) VALUES (?, ?, ?)", id, ctx.user_id, t)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(team = id, by = ctx.user_id, "team created");
    Ok(Redirect::to(&format!("/teams/{id}?done=created")).into_response())
}

// ---------------------------------------------------------------- a team's page

pub struct MemberRow {
    pub id: Id,
    pub username: String,
    pub initials: String,
    pub me: bool,
    pub joined: String,
}

pub struct InviteRow {
    pub id: Id,
    pub note: String,
    pub by: String,
    pub created: String,
    pub status: String,
    pub active: bool,
}

pub struct ShareRow {
    pub id: Id,
    pub goal: String,
    pub href: String,
    pub why: String,
    pub team: String,
    pub pending: bool,
}

pub struct MoveRow {
    pub id: Id,
    pub text: String,
    pub status: String,
    pub can_approve: bool,
    pub can_cancel: bool,
}

pub struct PolicyRow {
    pub key: &'static str,
    pub label: &'static str,
    /// Taken from the team above; the values shown are the ones that apply.
    pub inherited: bool,
    /// What the team above has for this row ("1"/"0"), to show at once when Inherited is ticked.
    pub up: [&'static str; 3],
    /// No team can be in this relation to a team with no parent; it still passes on when inherited.
    pub not_here: bool,
    pub share_in: bool,
    pub share_out: bool,
    pub name: bool,
}

pub struct UnownedRow {
    pub id: Id,
    pub title: String,
    pub href: String,
    pub kind: &'static str,
    pub was: String,
    pub since: String,
}

#[derive(Template)]
#[template(path = "team.html")]
struct TeamPage<'a> {
    theme: &'a str,
    focus_count: usize,
    nav: &'a str,
    csrf: &'a str,
    username: &'a str,
    initials: String,
    id: Id,
    name: String,
    parent: String,
    members: Vec<MemberRow>,
    sole: bool,
    invites: Vec<InviteRow>,
    new_link: Option<(Id, String)>,
    children: Vec<(Id, String, bool)>,
    moves: Vec<MoveRow>,
    move_targets: Vec<Option_>,
    has_parent: bool,
    pending_in: Vec<ShareRow>,
    shares_in: Vec<ShareRow>,
    shares_out: Vec<ShareRow>,
    policy: Vec<PolicyRow>,
    accept: bool,
    accept_inherited: bool,
    up_accept: &'static str,
    inherit_all: bool,
    inherit_from: String,
    /// Has a team above to inherit from.
    can_inherit: bool,
    ceil_share_in: bool,
    ceil_share_out: bool,
    ceil_names: bool,
    ceilings_above: Vec<String>,
    unowned: Vec<UnownedRow>,
    error: Option<&'static str>,
    done: Option<&'static str>,
}

#[derive(Deserialize)]
pub struct TeamQuery {
    error: Option<String>,
    done: Option<String>,
}

/// Signed in, and a member of `team`; otherwise a redirect or the same 404 as a team that doesn't
/// exist (so membership of other teams isn't revealed).
async fn member_ctx(
    app: &AppState,
    jar: &CookieJar,
    csrf: Option<&str>,
    team: Id,
) -> Result<std::result::Result<Ctx, Response>> {
    let ctx = match require_user(app, jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(Err(r)),
    };
    if let Some(t) = csrf
        && !ctx.csrf_ok(t)
    {
        return Ok(Err(forbidden()));
    }
    if !is_member(&app.db, team, ctx.user_id).await? {
        return Ok(Err(not_found()));
    }
    Ok(Ok(ctx))
}

pub(crate) fn not_found() -> Response {
    let page = crate::error_page("Not found", "That team doesn’t exist, or you’re not a member.");
    (axum::http::StatusCode::NOT_FOUND, axum::response::Html(page)).into_response()
}

pub async fn show(
    State(app): State<Shared>,
    jar: CookieJar,
    Path(id): Path<Id>,
    Query(q): Query<TeamQuery>,
) -> Result<Response> {
    let ctx = match member_ctx(&app, &jar, None, id).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    let db = &app.db;
    let me = ctx.user_id;
    let mine = mine(db, me).await?;
    let f = forest(db, &mine).await?;
    let Some(team) = f.teams.get(&id) else { return Ok(not_found()) };
    let names = store::usernames(db).await?;
    let t = now();
    let members = sqlx::query!(
        r#"SELECT u.id AS "id!", u.username, m.joined_at FROM team_members m JOIN users u ON u.id = m.user_id
           WHERE m.team_id = ? ORDER BY u.username"#,
        id
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| MemberRow {
        id: r.id,
        initials: initials(&r.username),
        me: r.id == me,
        username: r.username,
        joined: date(r.joined_at),
    })
    .collect::<Vec<_>>();
    let shown_since = t - 30 * 86_400;
    let invites = sqlx::query!(
        r#"SELECT i.id AS "id!", i.note, i.created_by, i.created_at, i.expires_at, i.used_by, i.answer, i.revoked_at
           FROM team_invites i WHERE i.team_id = ? AND i.created_at > ? ORDER BY i.created_at DESC"#,
        id,
        shown_since
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| {
        let name = |u: Option<Id>| u.and_then(|u| names.get(&u).cloned()).unwrap_or_else(|| "someone".into());
        let (status, active) = match (r.answer.as_deref(), r.revoked_at) {
            (Some("accepted"), _) => (format!("Used: {} joined", name(r.used_by)), false),
            (Some(_), _) => (format!("Declined by {}", name(r.used_by)), false),
            (None, Some(_)) => ("Revoked".to_string(), false),
            _ if r.expires_at <= t => ("Expired".to_string(), false),
            _ => (format!("Open until {}", date(r.expires_at)), true),
        };
        InviteRow { id: r.id, note: r.note, by: name(Some(r.created_by)), created: date(r.created_at), status, active }
    })
    .collect();
    // A link just made for this team, shown once.
    let new_link = app.flash.take(&ctx.session.reference()).team_invite.filter(|(team, _)| *team == id);
    let children = f
        .children(id)
        .iter()
        .filter(|c| f.name_visible(**c, &mine))
        .map(|c| (*c, f.teams[c].name.clone(), mine.contains(c)))
        .collect();
    let parent = f.parent(id).filter(|p| f.name_visible(*p, &mine)).map(|p| f.path(p, &mine)).unwrap_or_default();
    // Proposals involving this team.
    let moves = sqlx::query!(
        r#"SELECT m.id AS "id!", m.team_id, m.new_parent_id, m.proposed_by, m.team_ok_by, m.parent_ok_by,
                  t.name AS team_name, p.name AS "parent_name?"
           FROM team_moves m JOIN teams t ON t.id = m.team_id LEFT JOIN teams p ON p.id = m.new_parent_id
           WHERE m.status = 'pending' AND (m.team_id = ? OR m.new_parent_id = ?) ORDER BY m.created_at"#,
        id,
        id
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| {
        let who = names.get(&r.proposed_by).cloned().unwrap_or_else(|| "Someone".into());
        let text = match &r.parent_name {
            Some(p) => format!("{who} proposes putting {} under {p}", r.team_name),
            None => format!("{who} proposes that {} leaves its parent", r.team_name),
        };
        let mut waits = Vec::new();
        if r.team_ok_by.is_none() {
            waits.push(format!("a member of {}", r.team_name));
        }
        if r.new_parent_id.is_some() && r.parent_ok_by.is_none() {
            waits.push(format!("a member of {}", r.parent_name.clone().unwrap_or_default()));
        }
        let can_approve = r.proposed_by != me
            && ((r.team_ok_by.is_none() && mine.contains(&r.team_id))
                || (r.parent_ok_by.is_none() && r.new_parent_id.is_some_and(|p| mine.contains(&p))));
        MoveRow {
            id: r.id,
            text,
            status: format!("Waiting for {}", waits.join(" and ")),
            can_approve,
            can_cancel: r.proposed_by == me,
        }
    })
    .collect();
    let below = f.subtree(id);
    let move_targets = mine
        .iter()
        .filter(|t| !below.contains(t) && f.parent(id) != Some(**t))
        .map(|t| Option_ { value: *t, label: f.path(*t, &mine), selected: false })
        .collect::<Vec<_>>();
    let share_rows = |incoming: bool| async move {
        let rows = sqlx::query!(
            r#"SELECT s.id AS "id!", s.status, s.from_team, s.to_team, n.id AS "node_id!", n.title, n.why
               FROM shares s JOIN nodes n ON n.id = s.node_id
               WHERE (? AND s.to_team = ?) OR (NOT ? AND s.from_team = ?) ORDER BY n.title"#,
            incoming,
            id,
            incoming,
            id
        )
        .fetch_all(db)
        .await?;
        let mut out = Vec::new();
        for r in rows {
            let other = if incoming { r.from_team } else { r.to_team };
            out.push(ShareRow {
                id: r.id,
                href: format!("/goals/{}", r.node_id),
                goal: r.title,
                why: r.why,
                team: name_of(db, other).await?.unwrap_or_default(),
                pending: r.status == "pending",
            });
        }
        Result::<Vec<ShareRow>>::Ok(out)
    };
    let incoming = share_rows(true).await?;
    let (pending_in, shares_in): (Vec<ShareRow>, Vec<ShareRow>) = incoming.into_iter().partition(|s| s.pending);
    let shares_out = share_rows(false).await?;
    let own = &team.policy;
    let p = f.effective(id).unwrap_or(own);
    let has_parent = f.parent(id).is_some();
    let inherit_from = match f.parent(id) {
        Some(up) if f.name_visible(up, &mine) => f.teams[&up].name.clone(),
        _ => "the team above".into(),
    };
    let up = f.parent(id).and_then(|u| f.effective(u)).cloned().unwrap_or_default();
    let flag = |on: bool| if on { "1" } else { "0" };
    let policy = Relation::ALL
        .iter()
        .map(|r| PolicyRow {
            key: r.key(),
            label: r.label(),
            inherited: has_parent && own.inherit_rows & r.bit() != 0,
            up: [
                flag(up.share_in & r.bit() != 0),
                flag(up.share_out & r.bit() != 0),
                flag(up.name_visible & r.bit() != 0),
            ],
            not_here: !has_parent && r.needs_a_parent(),
            share_in: p.share_in & r.bit() != 0,
            share_out: p.share_out & r.bit() != 0,
            name: p.name_visible & r.bit() != 0,
        })
        .collect();
    let ceilings_above = f
        .chain(id)
        .into_iter()
        .skip(1)
        .filter_map(|a| {
            let ap = &f.teams[&a].policy;
            let mut what = Vec::new();
            if ap.ceil_share_in {
                what.push("shares in");
            }
            if ap.ceil_share_out {
                what.push("shares out");
            }
            if ap.ceil_names {
                what.push("names");
            }
            let shown = if f.name_visible(a, &mine) { f.teams[&a].name.clone() } else { "A team above".into() };
            (!what.is_empty()).then(|| format!("{shown} keeps {} inside its part of the hierarchy.", what.join(", ")))
        })
        .collect();
    // Items without an owner, for any member to claim (T13, P15). Private ones are named only for
    // those who can read them.
    let world = World::load(db, me).await?;
    let mut unowned: Vec<UnownedRow> = world
        .nodes
        .values()
        .filter(|n| n.space == Space::Team(id) && n.owner_id.is_none())
        .map(|n| {
            let readable = world.access(me, n.id).can_read();
            UnownedRow {
                id: n.id,
                title: if readable {
                    n.title.clone()
                } else {
                    format!("A private {}", if n.is_goal() { "goal" } else { "task" })
                },
                href: if readable { n.href() } else { String::new() },
                kind: if n.is_goal() { "Goal" } else { "Task" },
                was: String::new(),
                since: String::new(),
            }
        })
        .collect();
    for u in &mut unowned {
        if let Some(r) = sqlx::query!("SELECT previous_owner_id, unowned_since FROM nodes WHERE id = ?", u.id)
            .fetch_optional(db)
            .await?
        {
            u.was = r.previous_owner_id.and_then(|p| names.get(&p).cloned()).unwrap_or_else(|| "unknown".into());
            u.since = r.unowned_since.map(date).unwrap_or_default();
        }
    }
    unowned.sort_by(|a, b| a.title.cmp(&b.title));
    let sole = members.len() == 1;
    page(TeamPage {
        focus_count: crate::updates::badge(db, me).await?,
        theme: &ctx.theme,
        nav: "teams",
        csrf: &ctx.session.csrf_token,
        username: &ctx.username,
        initials: initials(&ctx.username),
        id,
        name: team.name.clone(),
        parent,
        members,
        sole,
        invites,
        new_link,
        children,
        moves,
        move_targets,
        has_parent: f.parent(id).is_some(),
        pending_in,
        shares_in,
        shares_out,
        policy,
        accept: p.share_in_accept,
        accept_inherited: has_parent && own.inherit_accept,
        up_accept: flag(up.share_in_accept),
        inherit_all: has_parent && own.inherit_rows == fluxo_core::teams::WHOLE_TREE && own.inherit_accept,
        inherit_from,
        can_inherit: has_parent,
        ceil_share_in: p.ceil_share_in,
        ceil_share_out: p.ceil_share_out,
        ceil_names: p.ceil_names,
        ceilings_above,
        unowned,
        error: error_text(q.error.as_deref()),
        done: done_text(q.done.as_deref()),
    })
}

fn back(team: Id, query: &str, anchor: &str) -> Response {
    let q = if query.is_empty() { String::new() } else { format!("?{query}") };
    Redirect::to(&format!("/teams/{team}{q}#{anchor}")).into_response()
}

// ---------------------------------------------------------------- team actions

#[derive(Deserialize)]
pub struct TeamForm {
    csrf: String,
    action: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    user: Id,
    #[serde(default)]
    invite: Id,
    #[serde(default)]
    node: Id,
    #[serde(default)]
    target: String,
    #[serde(default)]
    confirm: String,
}

pub async fn act(
    State(app): State<Shared>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<Id>,
    Form(f): Form<TeamForm>,
) -> Result<Response> {
    let ctx = match member_ctx(&app, &jar, Some(&f.csrf), id).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    let (db, me, t) = (&app.db, ctx.user_id, now());
    match f.action.as_str() {
        "rename" => {
            let Ok(name) = clean_name(&f.name) else { return Ok(back(id, "error=name", "settings-h")) };
            let row = sqlx::query!("SELECT name, parent_id FROM teams WHERE id = ?", id).fetch_one(db).await?;
            if name == row.name {
                return Ok(back(id, "", "settings-h"));
            }
            if name_taken(db, row.parent_id, &name, id, me).await? {
                return Ok(back(id, "error=taken", "settings-h"));
            }
            sqlx::query!("UPDATE teams SET name = ? WHERE id = ?", name, id).execute(db).await?;
            team_event(db, id, Some(me), None, "renamed", json!({ "from": row.name })).await?;
            Ok(back(id, "done=renamed", "top"))
        }
        "invite" => {
            let mut raw = [0u8; 32];
            {
                use rand::Rng;
                rand::rng().fill_bytes(&mut raw);
            }
            let token = URL_SAFE_NO_PAD.encode(raw);
            let hash = crate::account::token_hash(&token);
            let note: String = crate::views::clean(&f.note, false).chars().take(200).collect();
            let (iid, expires) = (fresh_id(), t + INVITE_DAYS * 86_400);
            sqlx::query!(
                "INSERT INTO team_invites (id, team_id, token_hash, note, created_by, created_at, expires_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
                iid,
                id,
                hash,
                note,
                me,
                t,
                expires
            )
            .execute(db)
            .await?;
            let base =
                app.public_url.clone().unwrap_or_else(|| crate::settings::link_base(&headers, app.secure_cookies));
            // Shown once, on the next page, and never stored (only its hash is).
            app.flash.put(
                ctx.session.reference(),
                crate::settings::Shown {
                    team_invite: Some((id, format!("{base}/teams/join/{token}"))),
                    ..Default::default()
                },
            );
            Ok(Redirect::to(&format!("/teams/{id}")).into_response())
        }
        "revoke" => {
            sqlx::query!(
                "UPDATE team_invites SET revoked_at = ? WHERE id = ? AND team_id = ? AND used_at IS NULL AND revoked_at IS NULL",
                t,
                f.invite,
                id
            )
            .execute(db)
            .await?;
            Ok(back(id, "", "invites-h"))
        }
        "remove" => {
            if f.user == me {
                return leave_self(&app, &ctx, id, &f.confirm).await;
            }
            match leave(&app, id, f.user, me).await? {
                Left::Last => Ok(back(id, "error=last", "members-h")),
                _ => Ok(back(id, "", "members-h")),
            }
        }
        "leave" => leave_self(&app, &ctx, id, &f.confirm).await,
        "propose" => {
            let target: Option<Id> = match f.target.trim() {
                "" | "none" => None,
                s => match s.parse::<Id>() {
                    Ok(p) if is_member(db, p, me).await? => Some(p),
                    _ => return Ok(forbidden()),
                },
            };
            propose_move(&app, &ctx, id, target).await
        }
        "claim" => {
            let ok = sqlx::query!(
                "UPDATE nodes SET owner_id = ?, previous_owner_id = NULL, unowned_since = NULL
                 WHERE id = ? AND team_id = ? AND owner_id IS NULL",
                me,
                f.node,
                id
            )
            .execute(db)
            .await?
            .rows_affected();
            if ok == 1 {
                store::record(db, f.node, me, "owner_changed", json!({ "from": null, "to": me, "how": "claimed" }))
                    .await?;
                tracing::info!(team = id, node = f.node, by = me, "item without an owner claimed");
                let href = sqlx::query_scalar!("SELECT kind FROM nodes WHERE id = ?", f.node).fetch_one(db).await?;
                let path = if href == "goal" { "goals" } else { "tasks" };
                return Ok(Redirect::to(&format!("/{path}/{}?done=claimed", f.node)).into_response());
            }
            Ok(back(id, "", "unowned-h"))
        }
        _ => Ok(forbidden()),
    }
}

async fn leave_self(app: &AppState, ctx: &Ctx, team: Id, confirm: &str) -> Result<Response> {
    match leave(app, team, ctx.user_id, ctx.user_id).await? {
        Left::Done | Left::NotMember => Ok(Redirect::to("/teams").into_response()),
        Left::Last => {
            // Ending a team deletes its goals: the name must be typed (T14).
            let name = name_of(&app.db, team).await?.unwrap_or_default();
            if confirm.trim() != name {
                return Ok(back(team, "error=confirm", "leave-h"));
            }
            if !end_team(app, team, ctx.user_id).await? {
                // Someone joined meanwhile: leave normally instead.
                leave(app, team, ctx.user_id, ctx.user_id).await?;
            }
            Ok(Redirect::to("/teams").into_response())
        }
    }
}

// ---------------------------------------------------------------- hierarchy proposals

async fn propose_move(app: &AppState, ctx: &Ctx, team: Id, target: Option<Id>) -> Result<Response> {
    let (db, me, t) = (&app.db, ctx.user_id, now());
    let current = sqlx::query_scalar!("SELECT parent_id FROM teams WHERE id = ?", team).fetch_one(db).await?;
    if current == target {
        return Ok(back(team, "", "hierarchy-h"));
    }
    if let Some(p) = target {
        let f = forest(db, &HashSet::from([team, p])).await?;
        if f.subtree(team).contains(&p) {
            return Ok(back(team, "error=loop", "hierarchy-h"));
        }
    }
    let open = sqlx::query_scalar!("SELECT COUNT(*) FROM team_moves WHERE team_id = ? AND status = 'pending'", team)
        .fetch_one(db)
        .await?;
    if open > 0 {
        return Ok(back(team, "error=pending", "hierarchy-h"));
    }
    // With no one else to ask in a team, the proposer speaks for it (P14).
    let alone = |n: usize| n <= 1;
    let team_ok = alone(members(db, team).await?.len()).then_some(me);
    let parent_ok = match target {
        Some(p) => alone(members(db, p).await?.len()).then_some(me),
        None => None,
    };
    let mid = fresh_id();
    sqlx::query!(
        "INSERT INTO team_moves (id, team_id, new_parent_id, proposed_by, created_at, team_ok_by, parent_ok_by)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
        mid,
        team,
        target,
        me,
        t,
        team_ok,
        parent_ok
    )
    .execute(db)
    .await?;
    if try_apply_move(app, mid).await? {
        return Ok(back(team, "done=moved", "hierarchy-h"));
    }
    Ok(back(team, "done=proposed", "hierarchy-h"))
}

/// Carry out a proposal once everyone needed has approved. Returns whether it happened.
async fn try_apply_move(app: &AppState, mid: Id) -> Result<bool> {
    let db = &app.db;
    let Some(m) = sqlx::query!(
        "SELECT team_id, new_parent_id, proposed_by, team_ok_by, parent_ok_by FROM team_moves WHERE id = ? AND status = 'pending'",
        mid
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(false);
    };
    if m.team_ok_by.is_none() || (m.new_parent_id.is_some() && m.parent_ok_by.is_none()) {
        return Ok(false);
    }
    let t = now();
    let old_parent = sqlx::query_scalar!("SELECT parent_id FROM teams WHERE id = ?", m.team_id).fetch_one(db).await?;
    let name = name_of(db, m.team_id).await?.unwrap_or_default();
    // Still possible? No loop, and no name clash beside its new siblings.
    let possible = match m.new_parent_id {
        Some(p) => {
            let f = forest(db, &HashSet::from([m.team_id, p])).await?;
            !f.subtree(m.team_id).contains(&p) && !name_taken(db, Some(p), &name, m.team_id, m.proposed_by).await?
        }
        None => !name_taken(db, None, &name, m.team_id, m.proposed_by).await?,
    };
    if !possible {
        sqlx::query!("UPDATE team_moves SET status = 'cancelled', resolved_at = ? WHERE id = ?", t, mid)
            .execute(db)
            .await?;
        return Ok(false);
    }
    if m.new_parent_id.is_none() {
        keep_inherited(db, &forest(db, &HashSet::from([m.team_id])).await?, m.team_id).await?;
    }
    sqlx::query!("UPDATE teams SET parent_id = ? WHERE id = ?", m.new_parent_id, m.team_id).execute(db).await?;
    sqlx::query!("UPDATE team_moves SET status = 'done', resolved_at = ? WHERE id = ?", t, mid).execute(db).await?;
    let parent = match m.new_parent_id {
        Some(p) => name_of(db, p).await?,
        None => None,
    };
    team_event(db, m.team_id, Some(m.proposed_by), None, "moved", json!({ "parent": parent })).await?;
    tracing::info!(team = m.team_id, parent = ?m.new_parent_id, "team moved in the hierarchy");
    let seeds: HashSet<Id> = [m.team_id].into_iter().chain(old_parent).chain(m.new_parent_id).collect();
    reconcile_shares(db, &seeds).await?;
    Ok(true)
}

#[derive(Deserialize)]
pub struct AnswerForm {
    csrf: String,
    answer: String,
}

pub async fn answer_move(
    State(app): State<Shared>,
    jar: CookieJar,
    Path(mid): Path<Id>,
    Form(f): Form<AnswerForm>,
) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    if !ctx.csrf_ok(&f.csrf) {
        return Ok(forbidden());
    }
    let (db, me, t) = (&app.db, ctx.user_id, now());
    let Some(m) = sqlx::query!(
        "SELECT team_id, new_parent_id, proposed_by, team_ok_by, parent_ok_by FROM team_moves WHERE id = ? AND status = 'pending'",
        mid
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(Redirect::to("/teams").into_response());
    };
    let in_team = is_member(db, m.team_id, me).await?;
    let in_parent = match m.new_parent_id {
        Some(p) => is_member(db, p, me).await?,
        None => false,
    };
    if !in_team && !in_parent {
        return Ok(not_found());
    }
    let home = if in_team { m.team_id } else { m.new_parent_id.unwrap_or(m.team_id) };
    match f.answer.as_str() {
        "cancel" if m.proposed_by == me => {}
        "decline" if m.proposed_by != me => {}
        "approve" if m.proposed_by != me => {
            if in_team && m.team_ok_by.is_none() {
                sqlx::query!("UPDATE team_moves SET team_ok_by = ? WHERE id = ?", me, mid).execute(db).await?;
            }
            if in_parent && m.parent_ok_by.is_none() {
                sqlx::query!("UPDATE team_moves SET parent_ok_by = ? WHERE id = ?", me, mid).execute(db).await?;
            }
            let moved = try_apply_move(&app, mid).await?;
            return Ok(back(home, if moved { "done=moved" } else { "" }, "hierarchy-h"));
        }
        _ => return Ok(forbidden()),
    }
    sqlx::query!("UPDATE team_moves SET status = 'cancelled', resolved_at = ? WHERE id = ?", t, mid)
        .execute(db)
        .await?;
    Ok(back(home, "", "hierarchy-h"))
}

// ---------------------------------------------------------------- policy

pub async fn policy(
    State(app): State<Shared>,
    jar: CookieJar,
    Path(id): Path<Id>,
    Form(f): Form<HashMap<String, String>>,
) -> Result<Response> {
    let csrf = f.get("csrf").cloned().unwrap_or_default();
    let ctx = match member_ctx(&app, &jar, Some(&csrf), id).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    let db = &app.db;
    let before = forest(db, &HashSet::from([id])).await?;
    let Some(old) = before.teams.get(&id).map(|t| t.policy.clone()) else { return Ok(not_found()) };
    let new = read_policy(&f, &old, before.parent(id).is_some());
    let (accept, inherit_accept) = (new.share_in_accept as i64, new.inherit_accept as i64);
    let (cin, cout, cnames) = (new.ceil_share_in as i64, new.ceil_share_out as i64, new.ceil_names as i64);
    sqlx::query!(
        "UPDATE teams SET share_in = ?, share_in_accept = ?, share_out = ?, name_visible = ?,
                          ceil_share_in = ?, ceil_share_out = ?, ceil_names = ?, inherit_rows = ?, inherit_accept = ?
         WHERE id = ?",
        new.share_in,
        accept,
        new.share_out,
        new.name_visible,
        cin,
        cout,
        cnames,
        new.inherit_rows,
        inherit_accept,
        id
    )
    .execute(db)
    .await?;
    team_event(db, id, Some(ctx.user_id), None, "policy_changed", json!({})).await?;
    // Teams beneath hear when what applies to them changed: rows they inherit, or limits above.
    let after = forest(db, &HashSet::from([id])).await?;
    let above = name_of(db, id).await?.unwrap_or_default();
    let limits_changed = (old.ceil_share_in, old.ceil_share_out, old.ceil_names) != (cin != 0, cout != 0, cnames != 0);
    for t in after.subtree(id).into_iter().filter(|t| *t != id) {
        if limits_changed {
            team_event(db, t, None, None, "ceiling_changed", json!({ "above": above })).await?;
        } else if before.effective(t) != after.effective(t) {
            team_event(db, t, None, None, "inherited_changed", json!({ "above": above })).await?;
        }
    }
    reconcile_shares(db, &HashSet::from([id])).await?;
    Ok(back(id, "done=policy", "policy-h"))
}

/// The policy a submitted form asks for, as stored. Saving and previewing both use this, so a
/// preview is exactly what saving would do. Inheriting needs a team above; inherited rows keep
/// their stored values (unused while inherited) and the rest take the form's.
fn read_policy(f: &HashMap<String, String>, old: &Policy, has_parent: bool) -> Policy {
    let on = |k: &str| f.contains_key(k);
    let bits = |prefix: &str| {
        Relation::ALL.iter().filter(|r| on(&format!("{prefix}_{}", r.key()))).map(|r| r.bit()).sum::<i64>()
    };
    let all = has_parent && on("inherit_all");
    let inherit_rows = match (has_parent, all) {
        (false, _) => 0,
        (true, true) => fluxo_core::teams::WHOLE_TREE,
        (true, false) => bits("inherit"),
    };
    let inherit_accept = has_parent && (all || on("inherit_accept"));
    let keep = |submitted: i64, stored: i64| (submitted & !inherit_rows) | (stored & inherit_rows);
    Policy {
        share_in: keep(bits("in"), old.share_in),
        share_out: keep(bits("out"), old.share_out),
        name_visible: keep(bits("name"), old.name_visible),
        share_in_accept: if inherit_accept { old.share_in_accept } else { on("accept") },
        ceil_share_in: on("ceil_in"),
        ceil_share_out: on("ceil_out"),
        ceil_names: on("ceil_names"),
        inherit_rows,
        inherit_accept,
    }
}

/// One team whose dealings with this one would change.
pub struct TeamChange {
    pub team: String,
    pub gains: Vec<&'static str>,
    pub loses: Vec<&'static str>,
}

/// What saving a policy would do, for the person previewing it (who sees only what they could
/// see anyway: teams whose names they can see, and goals of their own teams).
#[derive(Default)]
pub struct Impact {
    pub changes: Vec<TeamChange>,
    /// Teams beneath (that the person can see) whose inherited rows would change.
    pub inheriting: Vec<String>,
    /// Shares that would end: (goal, from team, to team).
    pub ending: Vec<(String, String, String)>,
    /// Shares between other teams beneath that would end (named only to their members).
    pub ending_elsewhere: usize,
    pub approval: Option<&'static str>,
}

impl Impact {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
            && self.inheriting.is_empty()
            && self.ending.is_empty()
            && self.ending_elsewhere == 0
            && self.approval.is_none()
    }
}

async fn impact(db: &SqlitePool, viewer: Id, team: Id, before: &Forest, new: Policy) -> Result<Impact> {
    let mut teams: Vec<CoreTeam> = before.teams.values().cloned().collect();
    for t in &mut teams {
        if t.id == team {
            t.policy = new.clone();
        }
    }
    let after = Forest::new(teams);
    let mine = mine(db, viewer).await?;
    let visible: Vec<Id> = before.visible_outline(&mine).into_iter().map(|(t, _)| t).collect();
    let mut out = Impact::default();
    for &t in visible.iter().filter(|t| **t != team) {
        type Check = (&'static str, &'static str, fn(&Forest, Id, Id) -> bool);
        let checks: [Check; 3] = [
            ("can share goals with it", "can no longer share goals with it", |f, team, t| f.may_share(t, team)),
            ("can receive its goals", "can no longer receive its goals", |f, team, t| f.may_share(team, t)),
            ("can see its name", "can no longer see its name", |f, team, t| {
                f.allows(team, t, fluxo_core::teams::Rule::Name)
            }),
        ];
        let (mut gains, mut loses) = (Vec::new(), Vec::new());
        for (gain, lose, check) in checks {
            match (check(before, team, t), check(&after, team, t)) {
                (false, true) => gains.push(gain),
                (true, false) => loses.push(lose),
                _ => {}
            }
        }
        if !gains.is_empty() || !loses.is_empty() {
            out.changes.push(TeamChange { team: before.path(t, &mine), gains, loses });
        }
    }
    out.inheriting = after
        .subtree(team)
        .into_iter()
        .filter(|d| *d != team && visible.contains(d) && before.effective(*d) != after.effective(*d))
        .map(|d| before.path(d, &mine))
        .collect();
    out.inheriting.sort();
    let all = json_ids(before.teams.keys());
    for r in sqlx::query!(
        r#"SELECT s.from_team, s.to_team, n.title FROM shares s JOIN nodes n ON n.id = s.node_id
           WHERE s.from_team IN (SELECT value FROM json_each(?)) OR s.to_team IN (SELECT value FROM json_each(?))"#,
        all,
        all
    )
    .fetch_all(db)
    .await?
    {
        if !before.may_share(r.from_team, r.to_team) || after.may_share(r.from_team, r.to_team) {
            continue;
        }
        if mine.contains(&r.from_team) || mine.contains(&r.to_team) {
            let name = |t: Id| before.teams.get(&t).map(|x| x.name.clone()).unwrap_or_default();
            out.ending.push((r.title, name(r.from_team), name(r.to_team)));
        } else {
            out.ending_elsewhere += 1;
        }
    }
    let accept = |f: &Forest| f.effective(team).is_some_and(|p| p.share_in_accept);
    out.approval = match (accept(before), accept(&after)) {
        (true, false) => Some("Goals shared with it will be readable by every member at once, without approval."),
        (false, true) => Some("Goals shared with it will wait for a member to approve them."),
        _ => None,
    };
    Ok(out)
}

#[derive(Template)]
#[template(path = "_policy_impact.html")]
struct ImpactFragment<'a> {
    name: &'a str,
    impact: Impact,
}

#[derive(Template)]
#[template(path = "team_policy_preview.html")]
struct PreviewPage<'a> {
    theme: &'a str,
    focus_count: usize,
    nav: &'a str,
    csrf: &'a str,
    username: &'a str,
    initials: String,
    id: Id,
    name: &'a str,
    impact: Impact,
    /// The submitted form, to save as previewed.
    fields: Vec<(String, String)>,
}

/// What saving this policy would change, without saving it. With `?fragment=1` (for the page's
/// live preview) just the summary; otherwise a page with the summary and a button to save it.
pub async fn preview(
    State(app): State<Shared>,
    jar: CookieJar,
    Path(id): Path<Id>,
    Query(q): Query<HashMap<String, String>>,
    Form(f): Form<HashMap<String, String>>,
) -> Result<Response> {
    let csrf = f.get("csrf").cloned().unwrap_or_default();
    let ctx = match member_ctx(&app, &jar, Some(&csrf), id).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    let db = &app.db;
    let before = forest(db, &HashSet::from([id])).await?;
    let Some(team) = before.teams.get(&id) else { return Ok(not_found()) };
    let name = team.name.clone();
    let new = read_policy(&f, &team.policy, before.parent(id).is_some());
    let impact = impact(db, ctx.user_id, id, &before, new).await?;
    if q.contains_key("fragment") {
        return page(ImpactFragment { name: &name, impact });
    }
    let mut fields: Vec<(String, String)> = f.into_iter().filter(|(k, _)| k != "csrf").collect();
    fields.sort();
    page(PreviewPage {
        focus_count: crate::updates::badge(db, ctx.user_id).await?,
        theme: &ctx.theme,
        nav: "teams",
        csrf: &ctx.session.csrf_token,
        username: &ctx.username,
        initials: initials(&ctx.username),
        id,
        name: &name,
        impact,
        fields,
    })
}

/// A team losing its parent keeps the policy it had: inherited rows are fixed at their current
/// values, so nothing about who it deals with changes by surprise.
async fn keep_inherited<'c, E: sqlx::Executor<'c, Database = sqlx::Sqlite>>(db: E, f: &Forest, team: Id) -> Result<()> {
    let Some(p) = f.effective(team) else { return Ok(()) };
    let accept = p.share_in_accept as i64;
    sqlx::query!(
        "UPDATE teams SET share_in = ?, share_out = ?, name_visible = ?, share_in_accept = ?, inherit_rows = 0,
                          inherit_accept = 0 WHERE id = ?",
        p.share_in,
        p.share_out,
        p.name_visible,
        accept,
        team
    )
    .execute(db)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------- sharing goals

/// Teams the goal `node` (in `team`) can be shared with by `user`: teams whose names they can see,
/// that both teams' policies allow, and that don't have it already.
pub async fn share_targets(db: &SqlitePool, user: Id, team: Id, node: Id) -> Result<Vec<Option_>> {
    let mine = mine(db, user).await?;
    let f = forest(db, &mine).await?;
    let already: HashSet<Id> = sqlx::query_scalar!("SELECT to_team FROM shares WHERE node_id = ?", node)
        .fetch_all(db)
        .await?
        .into_iter()
        .collect();
    let mut v: Vec<Option_> = f
        .visible_outline(&mine)
        .into_iter()
        .map(|(t, _)| t)
        .filter(|t| *t != team && !already.contains(t) && f.may_share(team, *t))
        .map(|t| Option_ { value: t, label: f.path(t, &mine), selected: false })
        .collect();
    v.sort_by_key(|o| o.label.to_lowercase());
    Ok(v)
}

/// Shares of `node`, for the goal page: (share, team name, pending).
pub async fn shares_of(db: &SqlitePool, node: Id) -> Result<Vec<(Id, String, bool)>> {
    Ok(sqlx::query!(
        r#"SELECT s.id AS "id!", t.name, s.status FROM shares s JOIN teams t ON t.id = s.to_team
           WHERE s.node_id = ? ORDER BY t.name"#,
        node
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| (r.id, r.name, r.status == "pending"))
    .collect())
}

#[derive(Deserialize)]
pub struct ShareForm {
    csrf: String,
    to: Id,
}

/// Share a team goal with another team (T4): any member who can read it, if both policies allow.
pub async fn share(
    State(app): State<Shared>,
    jar: CookieJar,
    Path(node): Path<Id>,
    Form(f): Form<ShareForm>,
) -> Result<Response> {
    let (ctx, world, _) = crate::nodes::gate!(app, jar, f.csrf, node, fluxo_core::access::Access::Read);
    let db = &app.db;
    let n = &world.nodes[&node];
    let Space::Team(team) = n.space else { return Ok(forbidden()) };
    let ok = n.is_goal()
        && n.archived_at.is_none()
        && world.owns_space(n.space)
        && !world.is_private(node)
        && share_targets(db, ctx.user_id, team, node).await?.iter().any(|o| o.value == f.to);
    if !ok {
        return Ok(Redirect::to(&format!("/goals/{node}?error=share#sharing-h")).into_response());
    }
    // The receiving team's policy as it applies, inherited rows included.
    let accept = forest(db, &HashSet::from([f.to])).await?.effective(f.to).is_none_or(|p| p.share_in_accept);
    let (sid, t) = (fresh_id(), now());
    let status = if accept { "pending" } else { "active" };
    sqlx::query!(
        "INSERT INTO shares (id, node_id, from_team, to_team, shared_by, created_at, status) VALUES (?, ?, ?, ?, ?, ?, ?)",
        sid,
        node,
        team,
        f.to,
        ctx.user_id,
        t,
        status
    )
    .execute(db)
    .await?;
    let (from, to) = (name_of(db, team).await?.unwrap_or_default(), name_of(db, f.to).await?.unwrap_or_default());
    let detail = json!({ "goal": n.title, "goal_id": node, "from": from, "to": to });
    team_event(db, f.to, None, None, if accept { "share_offered" } else { "share_active" }, detail).await?;
    store::record(db, node, ctx.user_id, "shared", json!({ "team": to, "pending": accept })).await?;
    tracing::info!(node, from = team, to = f.to, by = ctx.user_id, "goal shared");
    Ok(Redirect::to(&format!("/goals/{node}?done={}#sharing-h", if accept { "offered" } else { "shared" }))
        .into_response())
}

/// Accept, decline or stop a share: members of the receiving team accept or decline a pending
/// one; members of either team stop an active one.
pub async fn answer_share(
    State(app): State<Shared>,
    jar: CookieJar,
    Path(sid): Path<Id>,
    Form(f): Form<AnswerForm>,
) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    if !ctx.csrf_ok(&f.csrf) {
        return Ok(forbidden());
    }
    let (db, me, t) = (&app.db, ctx.user_id, now());
    let Some(s) = sqlx::query!(
        r#"SELECT s.node_id, s.from_team, s.to_team, s.status, n.title FROM shares s JOIN nodes n ON n.id = s.node_id WHERE s.id = ?"#,
        sid
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(not_found());
    };
    let (in_from, in_to) = (is_member(db, s.from_team, me).await?, is_member(db, s.to_team, me).await?);
    if !in_from && !in_to {
        return Ok(not_found());
    }
    let (from, to) =
        (name_of(db, s.from_team).await?.unwrap_or_default(), name_of(db, s.to_team).await?.unwrap_or_default());
    let detail = json!({ "goal": s.title, "goal_id": s.node_id, "from": from, "to": to });
    let home = if in_to { s.to_team } else { s.from_team };
    match (f.answer.as_str(), s.status.as_str()) {
        ("accept", "pending") if in_to => {
            sqlx::query!(
                "UPDATE shares SET status = 'active', answered_by = ?, answered_at = ? WHERE id = ? AND status = 'pending'",
                me,
                t,
                sid
            )
            .execute(db)
            .await?;
            team_event(db, s.from_team, None, None, "share_accepted", detail.clone()).await?;
            team_event(db, s.to_team, Some(me), None, "share_active", detail).await?;
            return Ok(Redirect::to(&format!("/goals/{}", s.node_id)).into_response());
        }
        ("decline", "pending") if in_to => {
            sqlx::query!("DELETE FROM shares WHERE id = ?", sid).execute(db).await?;
            team_event(db, s.from_team, None, None, "share_declined", detail).await?;
        }
        ("stop", _) => {
            sqlx::query!("DELETE FROM shares WHERE id = ?", sid).execute(db).await?;
            let detail = json!({ "goal": s.title, "goal_id": s.node_id, "from": from, "to": to, "why": "stopped" });
            team_event(db, s.from_team, Some(me), None, "share_ended", detail.clone()).await?;
            team_event(db, s.to_team, Some(me), None, "share_ended", detail).await?;
            store::record(db, s.node_id, me, "unshared", json!({ "team": to })).await?;
            reconcile_roles(db, &[s.from_team]).await?;
            if in_from {
                return Ok(Redirect::to(&format!("/goals/{}#sharing-h", s.node_id)).into_response());
            }
        }
        _ => return Ok(forbidden()),
    }
    Ok(back(home, "", "shares-h"))
}

// ---------------------------------------------------------------- moving a Personal goal into a team

/// Teams `user` can move a Personal goal into.
pub async fn move_targets(db: &SqlitePool, user: Id) -> Result<Vec<Option_>> {
    my_team_options(db, user, None).await
}

#[derive(Deserialize)]
pub struct MoveForm {
    csrf: String,
    team: Id,
}

/// Move a top-level Personal goal, with everything homed beneath it, into one of the owner's
/// teams (T27). Refused while anything in it links to, or waits on, other Personal work.
pub async fn move_goal(
    State(app): State<Shared>,
    jar: CookieJar,
    Path(id): Path<Id>,
    Form(f): Form<MoveForm>,
) -> Result<Response> {
    let (ctx, world, _) = crate::nodes::gate!(app, jar, f.csrf, id, fluxo_core::access::Access::Own);
    let db = &app.db;
    let n = &world.nodes[&id];
    let me = ctx.user_id;
    if n.space != Space::Personal(me) || !n.is_goal() || world.parents.get(&id).is_some_and(|p| !p.is_empty()) {
        return Ok(forbidden());
    }
    if !is_member(db, f.team, me).await? {
        return Ok(forbidden());
    }
    // The goal and everything whose home chain leads to it.
    let moving: HashSet<Id> = world
        .nodes
        .values()
        .filter(|m| m.space == n.space && (m.id == id || world.home_chain(m.id).iter().any(|a| a.id == id)))
        .map(|m| m.id)
        .collect();
    let crosses = moving.iter().any(|m| {
        world.parents.get(m).into_iter().flatten().any(|p| !moving.contains(p))
            || world.children.get(m).into_iter().flatten().any(|c| !moving.contains(c))
            || world.needs_of(*m).iter().any(|d| !moving.contains(d))
            || world.needed_by(*m).iter().any(|d| !moving.contains(d))
    });
    if crosses {
        return Ok(Redirect::to(&format!("/goals/{id}?error=crossing#move-h")).into_response());
    }
    let ids = json_ids(&moving);
    sqlx::query!(
        "UPDATE nodes SET team_id = ?, space_user_id = NULL WHERE id IN (SELECT value FROM json_each(?))",
        f.team,
        ids
    )
    .execute(db)
    .await?;
    let name = name_of(db, f.team).await?.unwrap_or_default();
    store::record(db, id, me, "moved_to_team", json!({ "team": name })).await?;
    app.forecasts.lock().expect("forecast cache lock").remove(&Space::Personal(me));
    tracing::info!(node = id, team = f.team, items = moving.len(), by = me, "goal moved into a team");
    Ok(Redirect::to(&format!("/goals/{id}#top")).into_response())
}

// ---------------------------------------------------------------- joining through a link

#[derive(Template)]
#[template(path = "team_join.html")]
struct JoinPage<'a> {
    theme: &'a str,
    focus_count: usize,
    nav: &'a str,
    csrf: &'a str,
    username: &'a str,
    initials: String,
    token: &'a str,
    team: String,
    inviter: String,
    note: String,
    expires: String,
    already: bool,
    usable: bool,
}

struct LinkInfo {
    team: Id,
    name: String,
    inviter: String,
    note: String,
    expires: i64,
}

async fn link_info(db: &SqlitePool, token: &str) -> Result<Option<LinkInfo>> {
    let hash = crate::account::token_hash(token);
    let t = now();
    Ok(sqlx::query!(
        r#"SELECT i.team_id, t.name, u.username, i.note, i.expires_at FROM team_invites i
           JOIN teams t ON t.id = i.team_id JOIN users u ON u.id = i.created_by
           WHERE i.token_hash = ? AND i.used_at IS NULL AND i.revoked_at IS NULL AND i.expires_at > ?"#,
        hash,
        t
    )
    .fetch_optional(db)
    .await?
    .map(|r| LinkInfo { team: r.team_id, name: r.name, inviter: r.username, note: r.note, expires: r.expires_at }))
}

pub async fn join_page(State(app): State<Shared>, jar: CookieJar, Path(token): Path<String>) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => {
            // Signed out: come back here after signing in, rather than losing the link.
            let path = format!("/teams/join/{token}");
            if crate::session::is_join_path(&path) {
                let jar = CookieJar::new().add(crate::session::next_cookie(&path, app.secure_cookies));
                return Ok((jar, r).into_response());
            }
            return Ok(r);
        }
    };
    let info = link_info(&app.db, &token).await?;
    let already = match &info {
        Some(i) => is_member(&app.db, i.team, ctx.user_id).await?,
        None => false,
    };
    page(JoinPage {
        focus_count: crate::updates::badge(&app.db, ctx.user_id).await?,
        theme: &ctx.theme,
        nav: "teams",
        csrf: &ctx.session.csrf_token,
        username: &ctx.username,
        initials: initials(&ctx.username),
        token: &token,
        usable: info.is_some(),
        team: info.as_ref().map(|i| i.name.clone()).unwrap_or_default(),
        inviter: info.as_ref().map(|i| i.inviter.clone()).unwrap_or_default(),
        note: info.as_ref().map(|i| i.note.clone()).unwrap_or_default(),
        expires: info.as_ref().map(|i| date(i.expires)).unwrap_or_default(),
        already,
    })
}

pub async fn join_answer(
    State(app): State<Shared>,
    jar: CookieJar,
    Path(token): Path<String>,
    Form(f): Form<AnswerForm>,
) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    if !ctx.csrf_ok(&f.csrf) {
        return Ok(forbidden());
    }
    let (db, me, t) = (&app.db, ctx.user_id, now());
    let Some(info) = link_info(db, &token).await? else {
        return Ok(Redirect::to("/teams?error=link").into_response());
    };
    if is_member(db, info.team, me).await? {
        return Ok(Redirect::to(&format!("/teams/{}", info.team)).into_response());
    }
    let answer = if f.answer == "accept" { "accepted" } else { "declined" };
    let hash = crate::account::token_hash(&token);
    let mut tx = db.begin().await?;
    // Single use: only one answer can claim the link, however many arrive at once.
    let claimed = sqlx::query!(
        "UPDATE team_invites SET used_by = ?, used_at = ?, answer = ?
         WHERE token_hash = ? AND used_at IS NULL AND revoked_at IS NULL AND expires_at > ?",
        me,
        t,
        answer,
        hash,
        t
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if claimed != 1 {
        return Ok(Redirect::to("/teams?error=link").into_response());
    }
    if answer == "accepted" {
        let by = sqlx::query_scalar!("SELECT created_by FROM team_invites WHERE token_hash = ?", hash)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query!(
            "INSERT INTO team_members (team_id, user_id, joined_at, invited_by) VALUES (?, ?, ?, ?) ON CONFLICT DO NOTHING",
            info.team,
            me,
            t,
            by
        )
        .execute(&mut *tx)
        .await?;
        team_event(&mut *tx, info.team, Some(me), None, "joined", json!({})).await?;
    }
    tx.commit().await?;
    if answer == "accepted" {
        return Ok(Redirect::to(&format!("/teams/{}?done=joined", info.team)).into_response());
    }
    Ok(Redirect::to("/teams").into_response())
}

/// What to call each space in `world` (T25): "Personal", the team's name, or "Shared from …".
pub async fn space_labels(db: &SqlitePool, world: &World) -> Result<HashMap<Space, String>> {
    let mut out = HashMap::new();
    for space in world.spaces().into_iter().chain([Space::Personal(world.viewer)]) {
        let label = match space {
            Space::Personal(u) if u == world.viewer => "Personal".to_string(),
            Space::Personal(_) => continue,
            Space::Team(t) => {
                let name = name_of(db, t).await?.unwrap_or_default();
                if world.owns_space(space) { name } else { format!("Shared from {name}") }
            }
        };
        out.insert(space, label);
    }
    Ok(out)
}

/// Where a new top-level goal can go: Personal, or one of the person's teams.
pub async fn space_options(db: &SqlitePool, user: Id, selected: Option<Id>) -> Result<Vec<Option_>> {
    my_team_options(db, user, selected).await
}

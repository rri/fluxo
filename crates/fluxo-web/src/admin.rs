//! Administrator tools (in Settings): who is an Administrator. Plus deleting your own account
//! (T18): you leave each of your teams, which hands your items there over as leaving does (T13),
//! or ends a team you're the last member of (T14); your Personal space is deleted.
//!
//! Administrators see nothing of teams or anyone's goals (T17).

use askama::Template;
use axum::extract::{Form, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;
use sqlx::SqlitePool;

use crate::store::Id;
use crate::util::ago;
use crate::{Ctx, Result, Shared, forbidden, now, page, require_user};

pub struct AdminPerson {
    pub id: Id,
    pub username: String,
    pub is_admin: bool,
    pub tfa: bool,
    pub active: String,
    pub me: bool,
}

pub async fn people(db: &SqlitePool, me: Id) -> Result<Vec<AdminPerson>> {
    let t = now();
    Ok(sqlx::query!(
        r#"SELECT u.id AS "id!", u.username, u.is_administrator, u.totp_enabled, u.created_at,
                  (SELECT MAX(last_seen_at) FROM sessions s WHERE s.user_id = u.id) AS "seen?: i64"
           FROM users u WHERE u.deleted_at IS NULL ORDER BY u.is_administrator DESC, u.username"#
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| AdminPerson {
        id: r.id,
        username: r.username,
        is_admin: r.is_administrator != 0,
        tfa: r.totp_enabled != 0,
        active: r.seen.map(|s| ago(s, t)).unwrap_or_else(|| "Never signed in".into()),
        me: r.id == me,
    })
    .collect())
}

async fn admin_count(db: &SqlitePool) -> Result<i64> {
    Ok(sqlx::query_scalar!("SELECT COUNT(*) FROM users WHERE is_administrator = 1 AND deleted_at IS NULL")
        .fetch_one(db)
        .await?)
}

fn back(query: &str, anchor: &str) -> Response {
    Redirect::to(&format!("/settings?{query}#{anchor}")).into_response()
}

async fn admin(app: &crate::AppState, jar: &CookieJar, csrf: &str) -> Result<std::result::Result<Ctx, Response>> {
    let ctx = match require_user(app, jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(Err(r)),
    };
    if !ctx.csrf_ok(csrf) || !ctx.is_admin {
        return Ok(Err(forbidden()));
    }
    Ok(Ok(ctx))
}

#[derive(Deserialize)]
pub struct RoleForm {
    csrf: String,
    user: Id,
    admin: String,
}

/// Make someone an Administrator, or remove the role. The last Administrator can't be removed.
pub async fn set_role(State(app): State<Shared>, jar: CookieJar, Form(f): Form<RoleForm>) -> Result<Response> {
    let ctx = match admin(&app, &jar, &f.csrf).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    let make = f.admin == "1";
    if make {
        sqlx::query!("UPDATE users SET is_administrator = 1 WHERE id = ? AND deleted_at IS NULL", f.user)
            .execute(&app.db)
            .await?;
    } else {
        // One statement, so two Administrators removing each other at once can't leave none.
        let n = sqlx::query!(
            "UPDATE users SET is_administrator = 0 WHERE id = ? AND is_administrator = 1
               AND (SELECT COUNT(*) FROM users WHERE is_administrator = 1 AND deleted_at IS NULL) > 1",
            f.user
        )
        .execute(&app.db)
        .await?
        .rows_affected();
        if n == 0 && admin_count(&app.db).await? <= 1 {
            return Ok(back("error=last-admin", "roles-h"));
        }
    }
    tracing::info!(by = ctx.user_id, user = f.user, administrator = make, "Administrator role changed");
    let done = if make { "done=admin-added" } else { "done=admin-removed" };
    Ok(back(&format!("{done}&user={}", f.user), "roles-h"))
}

// ---------------------------------------------------------------- deleting your account

#[derive(Template)]
#[template(path = "account_delete.html")]
struct DeletePage<'a> {
    theme: &'a str,
    nav: &'a str,
    csrf: &'a str,
    username: &'a str,
    me: crate::Me,
    focus_count: usize,
    /// Teams you'd leave (your items there pass on; whether you're the manager), and teams that
    /// end with you.
    leaving: Vec<(String, bool)>,
    ending: Vec<String>,
    personal: i64,
    last_admin: bool,
    error: Option<&'static str>,
}

/// Your teams, split into those others remain in and those you're the last member of.
type MyTeams = Vec<(Id, String, bool)>;

async fn my_teams(db: &SqlitePool, me: Id) -> Result<(MyTeams, MyTeams)> {
    let rows = sqlx::query!(
        r#"SELECT t.id AS "id!", t.name, (SELECT COUNT(*) FROM team_members o WHERE o.team_id = t.id) AS "n!: i64",
                  EXISTS (SELECT 1 FROM team_managers g WHERE g.team_id = t.id AND g.user_id = ?) AS "manager!: bool"
           FROM teams t JOIN team_members m ON m.team_id = t.id WHERE m.user_id = ? ORDER BY t.name"#,
        me,
        me
    )
    .fetch_all(db)
    .await?;
    let (ending, leaving): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| r.n <= 1);
    Ok((
        leaving.into_iter().map(|r| (r.id, r.name, r.manager)).collect(),
        ending.into_iter().map(|r| (r.id, r.name, r.manager)).collect(),
    ))
}

async fn delete_page_for(app: &crate::AppState, ctx: &Ctx, error: Option<&'static str>) -> Result<Response> {
    let (leaving, ending) = my_teams(&app.db, ctx.user_id).await?;
    let personal = sqlx::query_scalar!("SELECT COUNT(*) FROM nodes WHERE space_user_id = ?", ctx.user_id)
        .fetch_one(&app.db)
        .await?;
    page(DeletePage {
        theme: &ctx.theme,
        nav: "settings",
        csrf: &ctx.session.csrf_token,
        username: &ctx.username,
        me: ctx.me(),
        focus_count: crate::updates::badge(&app.db, ctx.user_id).await?,
        leaving: leaving.into_iter().map(|t| (t.1, t.2)).collect(),
        ending: ending.into_iter().map(|t| t.1).collect(),
        personal,
        last_admin: ctx.is_admin && admin_count(&app.db).await? <= 1,
        error,
    })
}

pub async fn delete_page(State(app): State<Shared>, jar: CookieJar) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    delete_page_for(&app, &ctx, None).await
}

#[derive(Deserialize)]
pub struct DeleteForm {
    csrf: String,
    #[serde(default)]
    confirm: String,
    #[serde(default)]
    password: String,
}

pub async fn delete_submit(
    State(app): State<Shared>,
    jar: CookieJar,
    axum::Extension(crate::throttle::ClientIp(ip)): axum::Extension<crate::throttle::ClientIp>,
    Form(f): Form<DeleteForm>,
) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    if !ctx.csrf_ok(&f.csrf) {
        return Ok(forbidden());
    }
    let only_admin = Some("You’re the only Administrator. Make someone else an Administrator first.");
    if ctx.is_admin && admin_count(&app.db).await? <= 1 {
        return delete_page_for(&app, &ctx, only_admin).await;
    }
    if f.confirm.trim().to_lowercase() != ctx.username {
        return delete_page_for(&app, &ctx, Some("Type your username exactly to confirm.")).await;
    }
    let hash =
        sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = ?", ctx.user_id).fetch_one(&app.db).await?;
    match crate::throttle::confirm_password(&app.db, &ctx.username, &ip, &hash, &f.password).await? {
        crate::throttle::Check::Ok => {}
        crate::throttle::Check::Wrong => {
            return delete_page_for(&app, &ctx, Some("That password isn’t right.")).await;
        }
        crate::throttle::Check::Blocked => return delete_page_for(&app, &ctx, Some(crate::throttle::MESSAGE)).await,
    }
    let (me, t) = (ctx.user_id, now());
    // Take the Administrator role away first, in one statement, so two Administrators deleting their
    // accounts at once can't leave none.
    if ctx.is_admin {
        let n = sqlx::query!(
            "UPDATE users SET is_administrator = 0 WHERE id = ? AND is_administrator = 1
               AND (SELECT COUNT(*) FROM users WHERE is_administrator = 1 AND deleted_at IS NULL) > 1",
            me
        )
        .execute(&app.db)
        .await?
        .rows_affected();
        if n == 0 {
            return delete_page_for(&app, &ctx, only_admin).await;
        }
    }
    // Leave every team: items pass on (T13), and teams with no one else end (T14).
    let (leaving, ending) = my_teams(&app.db, me).await?;
    for (team, _, _) in leaving.iter().chain(&ending) {
        if let crate::teams::Left::Last = crate::teams::leave(&app, *team, me, me).await?
            && !crate::teams::end_team(&app, *team, me).await?
        {
            // Someone joined meanwhile: leave normally instead.
            crate::teams::leave(&app, *team, me, me).await?;
        }
    }
    let mut tx = app.db.begin().await?;
    // The Personal space goes with the account (T18).
    sqlx::query!("DELETE FROM nodes WHERE space_user_id = ?", me).execute(&mut *tx).await?;
    sqlx::query!(
        "UPDATE transfers SET status = 'cancelled', resolved_at = ? WHERE (from_user = ? OR to_user = ?) AND status = 'pending'",
        t,
        me,
        me
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM memberships WHERE user_id = ?", me).execute(&mut *tx).await?;
    sqlx::query!("DELETE FROM recovery_codes WHERE user_id = ?", me).execute(&mut *tx).await?;
    sqlx::query!("DELETE FROM focus_snoozes WHERE user_id = ?", me).execute(&mut *tx).await?;
    // Keep the row (and username) so history still says who did what; it can never sign in again.
    sqlx::query!(
        "UPDATE users SET deleted_at = ?, is_administrator = 0, password_hash = '', totp_enabled = 0, totp_secret_enc = NULL,
                          totp_pending_enc = NULL WHERE id = ?",
        t,
        me
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM sessions WHERE user_id = ?", me).execute(&mut *tx).await?;
    crate::api::token::revoke_all(&mut tx, me).await?;
    // Their hours of activity (ST1).
    sqlx::query("DELETE FROM activity_hours WHERE user_id = ?").bind(me).execute(&mut *tx).await?;
    tx.commit().await?;
    app.forecasts.lock().expect("forecast cache lock").remove(&crate::store::Space::Personal(me));
    tracing::info!(user = me, teams_left = leaving.len(), teams_ended = ending.len(), "account deleted");
    Ok((crate::session::clear_cookie(jar), Redirect::to("/login")).into_response())
}

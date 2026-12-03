//! Settings › Access tokens (API8): each person's personal access tokens and connected apps. These
//! are for the signed-in browser only: no token can reach them, so a token can never make more
//! tokens or connect more apps.

use axum::Extension;
use axum::extract::{Form, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;

use super::client::host_of;
use super::scope::{ScopeInfo, Scopes, all_infos};
use super::token::{self, Kind, NewToken};
use crate::throttle::{Check, ClientIp};
use crate::util::date;
use crate::{AppState, Ctx, Result, Shared, now, require_user};

/// A personal token row: id, name, hint, scopes, expiry, last use.
type TokenTuple = (i64, String, String, String, Option<i64>, Option<i64>);

/// Personal tokens a person may have at once.
pub const MAX_TOKENS: i64 = 50;

pub struct TokenRow {
    pub id: i64,
    pub name: String,
    /// The token's first characters, e.g. fluxo_pat_3fA9.
    pub hint: String,
    pub read: Vec<ScopeInfo>,
    pub change: Vec<ScopeInfo>,
    pub expires: String,
    pub used: String,
}

pub struct AppRow {
    pub id: i64,
    pub host: String,
    pub read: Vec<ScopeInfo>,
    pub change: Vec<ScopeInfo>,
    pub since: String,
    pub used: String,
}

/// The Access tokens section of Settings.
pub struct AccessView {
    pub tokens: Vec<TokenRow>,
    pub apps: Vec<AppRow>,
    pub read: Vec<ScopeInfo>,
    pub change: Vec<ScopeInfo>,
    /// A token just made: (name, secret), shown this once.
    pub new_token: Option<(String, String)>,
    pub needs_code: bool,
}

fn split(s: &Scopes) -> (Vec<ScopeInfo>, Vec<ScopeInfo>) {
    s.infos().into_iter().partition(|i| !i.change)
}

fn used(at: Option<i64>) -> String {
    at.map_or("Never used".into(), |t| format!("Last used {}", date(t)))
}

pub async fn view(app: &AppState, user_id: i64, new_token: Option<(String, String)>) -> Result<AccessView> {
    let t = now();
    let tokens: Vec<TokenTuple> = sqlx::query_as(
        "SELECT id, name, hint, scopes, expires_at, last_used_at FROM api_tokens
         WHERE user_id = ? AND kind = 'personal' AND (expires_at IS NULL OR expires_at > ?)
         ORDER BY created_at DESC, id",
    )
    .bind(user_id)
    .bind(t)
    .fetch_all(&app.db)
    .await?;
    let apps: Vec<(i64, String, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT g.id, c.origin, g.scopes, g.created_at, g.last_used_at FROM oauth_grants g
         JOIN oauth_clients c ON c.id = g.client_id WHERE g.user_id = ? ORDER BY g.created_at DESC, g.id",
    )
    .bind(user_id)
    .fetch_all(&app.db)
    .await?;
    let all = Scopes::from_strs(all_infos().iter().map(|i| i.scope)).unwrap_or_default();
    let (read, change) = split(&all);
    let needs_code =
        sqlx::query_scalar!("SELECT totp_enabled FROM users WHERE id = ?", user_id).fetch_one(&app.db).await? != 0;
    Ok(AccessView {
        tokens: tokens
            .into_iter()
            .map(|(id, name, hint, scopes, expires_at, last)| {
                let (read, change) = split(&Scopes::stored(&scopes));
                TokenRow {
                    id,
                    name,
                    hint,
                    read,
                    change,
                    expires: expires_at.map_or("Never expires".into(), |e| format!("Expires {}", date(e))),
                    used: used(last),
                }
            })
            .collect(),
        apps: apps
            .into_iter()
            .map(|(id, origin, scopes, created, last)| {
                let (read, change) = split(&Scopes::stored(&scopes));
                AppRow {
                    id,
                    host: host_of(&origin),
                    read,
                    change,
                    since: format!("Connected {}", date(created)),
                    used: used(last),
                }
            })
            .collect(),
        read,
        change,
        new_token,
        needs_code,
    })
}

/// Checks the password (and the authenticator code, when two-factor is on) typed to confirm making
/// a token or allowing an app: either outlives this session, and acts without two-factor. `None`
/// when both are right, else the Settings error key.
pub(crate) async fn confirm(
    app: &AppState,
    ctx: &Ctx,
    ip: &str,
    password: &str,
    code: &str,
) -> Result<Option<&'static str>> {
    let u = sqlx::query!("SELECT password_hash, totp_enabled FROM users WHERE id = ?", ctx.user_id)
        .fetch_one(&app.db)
        .await?;
    match crate::throttle::confirm_password(&app.db, &ctx.username, ip, &u.password_hash, password).await? {
        Check::Ok => {}
        Check::Wrong => return Ok(Some("token-confirm")),
        Check::Blocked => return Ok(Some("throttled-token")),
    }
    if u.totp_enabled != 0 && !crate::twofa::accept_code(app, ctx.user_id, code.trim()).await? {
        crate::throttle::failed(&app.db, &ctx.username, ip).await?;
        return Ok(Some("token-confirm"));
    }
    Ok(None)
}

#[derive(Deserialize)]
pub struct NewTokenForm {
    csrf: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    expires: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    code: String,
}

fn back(key: &str, value: &str) -> Response {
    Redirect::to(&format!("/settings?{key}={value}#tok-h")).into_response()
}

/// Makes a personal access token. The form's checkboxes are named after scopes (`goals:read=1`).
pub async fn create(
    State(app): State<Shared>,
    jar: CookieJar,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Form(raw): Form<Vec<(String, String)>>,
) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    let get = |k: &str| raw.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let f = NewTokenForm {
        csrf: get("csrf"),
        name: get("name"),
        expires: get("expires"),
        password: get("password"),
        code: get("code"),
    };
    if !ctx.csrf_ok(&f.csrf) {
        return Ok(crate::forbidden());
    }
    let name = f.name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Ok(back("error", "token-name"));
    }
    let scopes = Scopes::from_strs(raw.iter().map(|(n, _)| n.as_str()).filter(|n| n.contains(':'))).unwrap_or_default();
    if scopes.is_empty() {
        return Ok(back("error", "token-scopes"));
    }
    let expires_at = match f.expires.as_str() {
        "never" => None,
        d @ ("30" | "90" | "365") => Some(now() + d.parse::<i64>().unwrap_or(90) * 86_400),
        _ => return Ok(back("error", "token-expiry")),
    };
    if let Some(e) = confirm(&app, &ctx, &ip, &f.password, &f.code).await? {
        return Ok(back("error", e));
    }
    let mut tx = app.db.begin().await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM api_tokens WHERE user_id = ? AND kind = 'personal' AND (expires_at IS NULL OR expires_at > ?)",
    )
    .bind(ctx.user_id)
    .bind(now())
    .fetch_one(&mut *tx)
    .await?;
    if count >= MAX_TOKENS {
        return Ok(back("error", "token-many"));
    }
    let (_, secret) = token::insert(
        &mut tx,
        NewToken { user_id: ctx.user_id, kind: Kind::Personal, grant_id: None, name, scopes: &scopes, expires_at },
    )
    .await?;
    tx.commit().await?;
    let shown = crate::settings::Shown { api_token: Some((name.to_string(), secret)), ..Default::default() };
    app.flash.put(ctx.session.reference(), shown);
    Ok(back("done", "token-made"))
}

#[derive(Deserialize)]
pub struct IdForm {
    csrf: String,
    id: i64,
}

pub async fn revoke(State(app): State<Shared>, jar: CookieJar, Form(f): Form<IdForm>) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    if !ctx.csrf_ok(&f.csrf) {
        return Ok(crate::forbidden());
    }
    sqlx::query("DELETE FROM api_tokens WHERE id = ? AND user_id = ? AND kind = 'personal'")
        .bind(f.id)
        .bind(ctx.user_id)
        .execute(&app.db)
        .await?;
    Ok(back("done", "token-revoked"))
}

/// Ends an app's access: the connection and all its tokens.
pub async fn disconnect(State(app): State<Shared>, jar: CookieJar, Form(f): Form<IdForm>) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    if !ctx.csrf_ok(&f.csrf) {
        return Ok(crate::forbidden());
    }
    sqlx::query("DELETE FROM oauth_grants WHERE id = ? AND user_id = ?")
        .bind(f.id)
        .bind(ctx.user_id)
        .execute(&app.db)
        .await?;
    Ok(back("done", "app-disconnected"))
}

//! Bearer tokens (API1): personal access tokens people make in Settings, and the access and refresh
//! tokens apps get through "Sign in with fluxo". Like session cookies, they're 32 random bytes and
//! only their SHA-256 is stored.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;

use super::error::ApiError;
use super::scope::Scopes;
use crate::util::fresh_id;
use crate::{Shared, now};

/// A token row: id, user, scopes, grant, last use, and its person's username.
type TokenRow = (i64, i64, String, Option<i64>, Option<i64>, String);

/// An app's access token lasts an hour; its refresh token 30 days from its last use.
pub const ACCESS_LIFETIME: i64 = 3600;
pub const REFRESH_LIFETIME: i64 = 30 * 86_400;
/// Requests per minute per token.
pub const PER_MINUTE: usize = 120;
/// Tokens that don't work, per minute per address: past this, the address is refused before any
/// token is looked at (API7).
pub const WRONG_PER_MINUTE: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Personal,
    Access,
    Refresh,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Personal => "personal",
            Kind::Access => "access",
            Kind::Refresh => "refresh",
        }
    }
    /// Recognizable prefixes, so a leaked token can be spotted (and secret scanners can match them).
    pub fn prefix(self) -> &'static str {
        match self {
            Kind::Personal => "fluxo_pat_",
            Kind::Access => "fluxo_at_",
            Kind::Refresh => "fluxo_rt_",
        }
    }
}

pub fn random_secret() -> String {
    use rand::Rng;
    let mut b = [0u8; 32];
    rand::rng().fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

pub fn hash(secret: &str) -> Vec<u8> {
    Sha256::digest(secret.as_bytes()).to_vec()
}

pub struct NewToken<'a> {
    pub user_id: i64,
    pub kind: Kind,
    pub grant_id: Option<i64>,
    pub name: &'a str,
    pub scopes: &'a Scopes,
    pub expires_at: Option<i64>,
}

/// Stores a new token and returns its ID and the secret (shown once).
pub async fn insert(conn: &mut SqliteConnection, t: NewToken<'_>) -> sqlx::Result<(i64, String)> {
    let secret = format!("{}{}", t.kind.prefix(), random_secret());
    let id = fresh_id();
    let hint: String = secret.chars().take(t.kind.prefix().len() + 4).collect();
    sqlx::query(
        "INSERT INTO api_tokens (id, user_id, kind, grant_id, name, token_hash, hint, scopes, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(t.user_id)
    .bind(t.kind.as_str())
    .bind(t.grant_id)
    .bind(t.name)
    .bind(hash(&secret))
    .bind(hint)
    .bind(t.scopes.to_string())
    .bind(now())
    .bind(t.expires_at)
    .execute(conn)
    .await?;
    Ok((id, secret))
}

/// Ends every token and app connection of a person (API9): after an Administrator's recovery code,
/// nothing the previous holder made should keep working; and when the account is deleted.
pub async fn revoke_all(conn: &mut SqliteConnection, user_id: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM api_tokens WHERE user_id = ?").bind(user_id).execute(&mut *conn).await?;
    sqlx::query("DELETE FROM oauth_grants WHERE user_id = ?").bind(user_id).execute(&mut *conn).await?;
    Ok(())
}

/// A request made with a valid bearer token.
#[derive(Debug, Clone)]
pub struct TokenAuth {
    pub token_id: i64,
    pub user_id: i64,
    pub username: String,
    pub scopes: Scopes,
}

impl TokenAuth {
    /// Refuses unless the token has `scope`.
    pub fn require(&self, scope: &'static str) -> Result<(), ApiError> {
        if self.scopes.allows(scope) { Ok(()) } else { Err(insufficient_scope(scope)) }
    }
}

pub fn insufficient_scope(scope: &str) -> ApiError {
    let mut e = ApiError::new(
        StatusCode::FORBIDDEN,
        "insufficient_scope",
        format!("This token doesn't allow that. It needs the {scope} scope."),
    );
    e.www_authenticate = Some(format!("Bearer realm=\"fluxo\", error=\"insufficient_scope\", scope=\"{scope}\""));
    e
}

fn invalid_token() -> ApiError {
    let mut e = ApiError::new(
        StatusCode::UNAUTHORIZED,
        "invalid_token",
        "This token isn't valid. It may have expired or been revoked.",
    );
    e.www_authenticate = Some("Bearer realm=\"fluxo\", error=\"invalid_token\"".into());
    e
}

fn no_token() -> ApiError {
    let mut e = ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", "Send a token: Authorization: Bearer <token>.");
    e.www_authenticate = Some("Bearer realm=\"fluxo\"".into());
    e
}

/// The token in `Authorization: Bearer …`. Cookies are never looked at.
fn bearer(parts: &Parts) -> Option<&str> {
    let v = parts.headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = v.trim().split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim()).filter(|t| !t.is_empty())
}

/// A usable token: personal or access (never refresh), unexpired, of an account that exists and
/// doesn't owe a new password.
pub async fn lookup(app: &crate::AppState, secret: &str) -> Result<Option<TokenAuth>, ApiError> {
    if !secret.starts_with(Kind::Personal.prefix()) && !secret.starts_with(Kind::Access.prefix()) {
        return Ok(None);
    }
    let t = now();
    let row: Option<TokenRow> = sqlx::query_as(
        "SELECT k.id, k.user_id, k.scopes, k.grant_id, k.last_used_at, u.username FROM api_tokens k
         JOIN users u ON u.id = k.user_id
         WHERE k.token_hash = ? AND k.kind IN ('personal', 'access') AND (k.expires_at IS NULL OR k.expires_at > ?)
           AND u.deleted_at IS NULL AND u.must_reset_password = 0",
    )
    .bind(hash(secret))
    .bind(t)
    .fetch_optional(&app.db)
    .await?;
    let Some((id, user_id, scopes, grant_id, last_used, username)) = row else { return Ok(None) };
    if last_used.is_none_or(|l| t - l > 3600) {
        sqlx::query("UPDATE api_tokens SET last_used_at = ? WHERE id = ?").bind(t).bind(id).execute(&app.db).await?;
        if let Some(g) = grant_id {
            sqlx::query("UPDATE oauth_grants SET last_used_at = ? WHERE id = ?")
                .bind(t)
                .bind(g)
                .execute(&app.db)
                .await?;
        }
    }
    Ok(Some(TokenAuth { token_id: id, user_id, username, scopes: Scopes::stored(&scopes) }))
}

impl FromRequestParts<Shared> for TokenAuth {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &Shared) -> Result<Self, ApiError> {
        if let Some(t) = parts.extensions.get::<TokenAuth>() {
            return Ok(t.clone());
        }
        let secret = bearer(parts).ok_or_else(no_token)?;
        let ip = parts.extensions.get::<crate::throttle::ClientIp>().map(|c| c.0.clone()).unwrap_or_default();
        if app.limits.exhausted("wrong-token", &ip, WRONG_PER_MINUTE, 60) {
            return Err(ApiError::too_many_requests());
        }
        let Some(auth) = lookup(app, secret).await? else {
            return Err(match app.limits.check("wrong-token", &ip, WRONG_PER_MINUTE) {
                Ok(()) => invalid_token(),
                Err(e) => e,
            });
        };
        app.limits.check("api", &auth.token_id.to_string(), PER_MINUTE)?;
        crate::stats::seen(app, auth.user_id).await;
        parts.extensions.insert(auth.clone());
        Ok(auth)
    }
}

/// Deletes expired tokens every hour (they no longer work anyway).
pub fn schedule_cleanup(db: sqlx::SqlitePool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            tick.tick().await;
            if let Err(e) = sqlx::query("DELETE FROM api_tokens WHERE expires_at <= ?").bind(now()).execute(&db).await {
                tracing::warn!("clearing expired tokens: {e}");
            }
        }
    });
}

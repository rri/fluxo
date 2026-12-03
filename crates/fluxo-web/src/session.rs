//! Server-side sessions (D8) with a per-session form token (D9).
//!
//! The cookie holds 32 random bytes (base64url). Only their SHA-256 is stored, so a leaked
//! database can't be used to hijack sessions. A session moves through stages:
//! `anonymous` → (password ok) → `second_factor` → (code ok) → `signed_in`. Each step up issues a
//! brand-new session ID, so an ID seen before sign-in is useless afterwards.

use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

use crate::now;

pub const COOKIE: &str = "fluxo_session";

/// Idle timeouts in seconds.
const ANONYMOUS_IDLE: i64 = 60 * 60;
const SECOND_FACTOR_IDLE: i64 = 10 * 60;
const SIGNED_IN_IDLE: i64 = 30 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Anonymous,
    SecondFactor,
    SignedIn,
}

impl Stage {
    fn as_str(self) -> &'static str {
        match self {
            Stage::Anonymous => "anonymous",
            Stage::SecondFactor => "second_factor",
            Stage::SignedIn => "signed_in",
        }
    }

    fn parse(s: &str) -> Option<Stage> {
        match s {
            "anonymous" => Some(Stage::Anonymous),
            "second_factor" => Some(Stage::SecondFactor),
            "signed_in" => Some(Stage::SignedIn),
            _ => None,
        }
    }

    fn idle_limit(self) -> i64 {
        match self {
            Stage::Anonymous => ANONYMOUS_IDLE,
            Stage::SecondFactor => SECOND_FACTOR_IDLE,
            Stage::SignedIn => SIGNED_IN_IDLE,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Session {
    id_hash: Vec<u8>,
    pub user_id: Option<i64>,
    pub stage: Stage,
    pub csrf_token: String,
    pub failed_attempts: i64,
}

fn random_token() -> String {
    let mut b = [0u8; 32];
    rand::rng().fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

fn hash_id(cookie_value: &str) -> Vec<u8> {
    Sha256::digest(cookie_value.as_bytes()).to_vec()
}

/// The session cookie. It lasts as long as a signed-in session may idle (30 days) rather than until
/// the browser closes, because iOS can end a home-screen app's browser session whenever the app
/// is closed (G19). Each page view renews it ([`renewal`]); the server's idle limits still decide.
pub(crate) fn cookie(value: String, secure: bool) -> Cookie<'static> {
    Cookie::build((COOKIE, value))
        .path("/")
        .http_only(true)
        .secure(secure)
        .same_site(SameSite::Lax)
        .max_age(time::Duration::seconds(SIGNED_IN_IDLE))
        .build()
}

/// The cookie to send back so a session in use doesn't expire on the device: the request's own
/// cookie value, if it has the shape of one fluxo issued.
pub(crate) fn renewal(value: &str, secure: bool) -> Option<Cookie<'static>> {
    let ours = value.len() == 43 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ours.then(|| cookie(value.to_string(), secure))
}

/// Constant-time comparison for form tokens.
pub fn token_matches(expected: &str, given: &str) -> bool {
    expected.len() == given.len() && expected.bytes().zip(given.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0
}

tokio::task_local! {
    /// A request made through the API (API3): the token's owner, as a signed-in session that lives
    /// only for this request. The API sets it around the form handler it runs; nothing else does, and
    /// it's never read from a cookie.
    pub static ACTING: Session;
}

impl Session {
    /// The session an API request acts in: signed in as `user_id`, with its own random reference
    /// (so one-time values shown after a post reach only this request) and CSRF token.
    pub fn acting(user_id: i64) -> Session {
        let mut id = [0u8; 32];
        rand::rng().fill_bytes(&mut id);
        Session {
            id_hash: id.to_vec(),
            user_id: Some(user_id),
            stage: Stage::SignedIn,
            csrf_token: random_token(),
            failed_attempts: 0,
        }
    }
}

/// Load the session named by the cookie, if it exists and hasn't idled out. Touches `last_seen_at`.
/// Within an API request, the acting session instead.
pub async fn load(db: &SqlitePool, jar: &CookieJar) -> sqlx::Result<Option<Session>> {
    if let Ok(s) = ACTING.try_with(Session::clone) {
        return Ok(Some(s));
    }
    let Some(c) = jar.get(COOKIE) else { return Ok(None) };
    let id_hash = hash_id(c.value());
    let row = sqlx::query!(
        r#"SELECT user_id, stage, csrf_token, failed_attempts, last_seen_at FROM sessions WHERE id_hash = ?"#,
        id_hash
    )
    .fetch_optional(db)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let Some(stage) = Stage::parse(&row.stage) else { return Ok(None) };
    let t = now();
    if t - row.last_seen_at > stage.idle_limit() {
        sqlx::query!("DELETE FROM sessions WHERE id_hash = ?", id_hash).execute(db).await?;
        return Ok(None);
    }
    sqlx::query!("UPDATE sessions SET last_seen_at = ? WHERE id_hash = ?", t, id_hash).execute(db).await?;
    Ok(Some(Session {
        id_hash,
        user_id: row.user_id,
        stage,
        csrf_token: row.csrf_token,
        failed_attempts: row.failed_attempts,
    }))
}

/// Create a new session and return it with the cookie that names it.
pub async fn create(
    db: &SqlitePool,
    jar: CookieJar,
    user_id: Option<i64>,
    stage: Stage,
    user_agent: &str,
    secure: bool,
) -> sqlx::Result<(Session, CookieJar)> {
    let value = random_token();
    let id_hash = hash_id(&value);
    let csrf_token = random_token();
    let t = now();
    let stage_str = stage.as_str();
    sqlx::query!(
        "INSERT INTO sessions (id_hash, user_id, stage, csrf_token, created_at, last_seen_at, user_agent)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
        id_hash,
        user_id,
        stage_str,
        csrf_token,
        t,
        t,
        user_agent
    )
    .execute(db)
    .await?;
    let session = Session { id_hash, user_id, stage, csrf_token, failed_attempts: 0 };
    Ok((session, jar.add(cookie(value, secure))))
}

/// Replace `old` with a new session at a higher stage (new ID, new form token).
pub async fn advance(
    db: &SqlitePool,
    jar: CookieJar,
    old: &Session,
    user_id: i64,
    stage: Stage,
    user_agent: &str,
    secure: bool,
) -> sqlx::Result<(Session, CookieJar)> {
    end(db, old).await?;
    create(db, jar, Some(user_id), stage, user_agent, secure).await
}

pub async fn end(db: &SqlitePool, s: &Session) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM sessions WHERE id_hash = ?", s.id_hash).execute(db).await?;
    Ok(())
}

/// Delete sessions that have idled out. Loading one deletes it too, but visitors who never come
/// back would otherwise leave their sessions behind (every visit to the sign-in page makes one).
pub async fn purge_expired(db: &SqlitePool) -> sqlx::Result<u64> {
    let t = now();
    let (anon, second, signed) = (t - ANONYMOUS_IDLE, t - SECOND_FACTOR_IDLE, t - SIGNED_IN_IDLE);
    let n = sqlx::query!(
        "DELETE FROM sessions WHERE (stage = 'anonymous' AND last_seen_at < ?)
            OR (stage = 'second_factor' AND last_seen_at < ?) OR (stage = 'signed_in' AND last_seen_at < ?)",
        anon,
        second,
        signed
    )
    .execute(db)
    .await?
    .rows_affected();
    let day_ago = t - 86_400;
    sqlx::query!("DELETE FROM sign_in_failures WHERE at < ?", day_ago).execute(db).await?;
    Ok(n)
}

/// Purge idle sessions every 15 minutes.
pub fn spawn_purge(db: SqlitePool) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(15 * 60));
        loop {
            tick.tick().await;
            match purge_expired(&db).await {
                Ok(n) if n > 0 => tracing::debug!(sessions = n, "purged idle sessions"),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "couldn't purge idle sessions"),
            }
        }
    });
}

/// Record a failed code entry and return the new count.
pub async fn record_failure(db: &SqlitePool, s: &Session) -> sqlx::Result<i64> {
    let row = sqlx::query!(
        "UPDATE sessions SET failed_attempts = failed_attempts + 1 WHERE id_hash = ? RETURNING failed_attempts",
        s.id_hash
    )
    .fetch_one(db)
    .await?;
    Ok(row.failed_attempts)
}

pub fn clear_cookie(jar: CookieJar) -> CookieJar {
    jar.remove(Cookie::build(COOKIE).path("/"))
}

impl Session {
    /// An opaque reference to this session for "sign out this device" forms. It's derived from
    /// the stored hash, so it can't be turned back into a working cookie.
    pub fn reference(&self) -> String {
        URL_SAFE_NO_PAD.encode(&self.id_hash)
    }
}

/// A signed-in session, for the Settings "Sessions" list.
pub struct Listed {
    pub reference: String,
    pub user_agent: String,
    pub last_seen_at: i64,
}

pub async fn list_signed_in(db: &SqlitePool, user_id: i64) -> sqlx::Result<Vec<Listed>> {
    let rows = sqlx::query!(
        "SELECT id_hash, user_agent, last_seen_at FROM sessions
         WHERE user_id = ? AND stage = 'signed_in' ORDER BY last_seen_at DESC",
        user_id
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Listed {
            reference: URL_SAFE_NO_PAD.encode(&r.id_hash),
            user_agent: r.user_agent,
            last_seen_at: r.last_seen_at,
        })
        .collect())
}

/// End one of `user_id`'s sessions, named by its [`Session::reference`].
pub async fn end_by_reference(db: &SqlitePool, user_id: i64, reference: &str) -> sqlx::Result<bool> {
    let Ok(id_hash) = URL_SAFE_NO_PAD.decode(reference) else { return Ok(false) };
    let n = sqlx::query!("DELETE FROM sessions WHERE id_hash = ? AND user_id = ?", id_hash, user_id)
        .execute(db)
        .await?
        .rows_affected();
    Ok(n == 1)
}

/// End every session of `user_id` except `keep`.
pub async fn end_others(db: &SqlitePool, user_id: i64, keep: &Session) -> sqlx::Result<u64> {
    let n = sqlx::query!("DELETE FROM sessions WHERE user_id = ? AND id_hash != ?", user_id, keep.id_hash)
        .execute(db)
        .await?
        .rows_affected();
    Ok(n)
}

/// A short description of a browser from its User-Agent, like "Firefox on Linux".
pub fn describe_agent(ua: &str) -> String {
    let browser = if ua.contains("Edg/") {
        "Edge"
    } else if ua.contains("Firefox/") {
        "Firefox"
    } else if ua.contains("Chrome/") {
        "Chrome"
    } else if ua.contains("Safari/") {
        "Safari"
    } else {
        "A browser"
    };
    let os = if ua.contains("iPhone") || ua.contains("iPad") {
        "iOS"
    } else if ua.contains("Android") {
        "Android"
    } else if ua.contains("Mac OS X") {
        "macOS"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("Linux") {
        "Linux"
    } else {
        "an unknown system"
    };
    format!("{browser} on {os}")
}

/// Where to go after signing in, when a signed-out person opened a team invitation link: kept for
/// 15 minutes in its own cookie, and only ever a `/teams/join/…` address (never an open redirect).
pub const NEXT_COOKIE: &str = "fluxo_next";

pub fn is_join_path(p: &str) -> bool {
    p.strip_prefix("/teams/join/").is_some_and(|t| {
        (1..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

/// Also a signed-out person answering an app's sign-in request (`/authorize/…`, API5).
pub fn is_authorize_path(p: &str) -> bool {
    p.strip_prefix("/authorize/").is_some_and(|t| {
        (1..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

/// The cookie holds only the link's token (letters, digits, `-`, `_`), or `a:` and the request's,
/// never a whole address.
pub fn next_cookie(path: &str, secure: bool) -> Cookie<'static> {
    let token = match (path.strip_prefix("/teams/join/"), path.strip_prefix("/authorize/")) {
        (Some(t), _) => t.to_string(),
        (_, Some(r)) if is_authorize_path(path) => format!("a:{r}"),
        _ => String::new(),
    };
    Cookie::build((NEXT_COOKIE, token))
        .path("/")
        .http_only(true)
        .secure(secure)
        .same_site(SameSite::Lax)
        .max_age(time::Duration::minutes(15))
        .build()
}

/// After a full sign-in: the remembered invitation (if any, and valid) instead of `default`, with
/// the cookie cleared either way.
pub fn after_sign_in(jar: CookieJar, default: &str) -> (CookieJar, String) {
    let next = jar.get(NEXT_COOKIE).map(|c| match c.value().strip_prefix("a:") {
        Some(r) => format!("/authorize/{r}"),
        None => format!("/teams/join/{}", c.value()),
    });
    let next = next.filter(|p| is_join_path(p) || is_authorize_path(p));
    let jar = jar.remove(Cookie::build(NEXT_COOKIE).path("/"));
    (jar, next.unwrap_or_else(|| default.to_string()))
}

#[cfg(test)]
mod next_tests {
    #[test]
    fn only_join_links_are_remembered() {
        assert!(super::is_join_path("/teams/join/abc_DEF-123"));
        for bad in [
            "/teams/join/",
            "//evil.example",
            "/teams/join/a/../../x",
            "https://evil.example/teams/join/x",
            "/settings",
            "/teams/join/a b",
        ] {
            assert!(!super::is_join_path(bad), "{bad}");
        }
    }
}

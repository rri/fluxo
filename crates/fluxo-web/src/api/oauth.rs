//! "Sign in with fluxo" (API5): OAuth 2.1 authorization codes with PKCE, for apps known by their
//! address (see `client.rs`).
//!
//! 1. The app sends the browser to `GET /oauth/authorize?…`. fluxo checks the app's address and
//!    redirect address (a bad one gets an error page here, never a redirect), remembers the request
//!    for 10 minutes, and sends the browser to `/authorize/<request>`.
//! 2. That page asks the person to sign in if needed, shows the account and exactly what the app
//!    asked for, and takes Allow (with the password, and the authenticator code when 2FA is on) or
//!    Deny. Either way the browser goes back to the app: `code`, `state` and `iss`, or `error`.
//! 3. The app, from its own page, posts the code with its PKCE verifier to `POST /oauth/token`
//!    (any origin; no cookies are read) and gets an access token (1 hour) and a refresh token (30
//!    days, replaced on every use; using an old one ends the app's access).

use std::collections::HashMap;
use std::sync::Mutex;

use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::{Extension, Json};
use axum_extra::extract::cookie::CookieJar;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;
use url::Url;

use super::client::{self, ClientId, host_of};
use super::scope::{ScopeInfo, Scopes};
use super::token::{self, ACCESS_LIFETIME, Kind, NewToken, REFRESH_LIFETIME, hash, random_secret};
use crate::throttle::ClientIp;
use crate::util::fresh_id;
use crate::{AppState, Result, Shared, now, require_user};

/// A refresh token row: id, user, grant, scopes, expiry, when it was exchanged.
type RefreshRow = (i64, i64, i64, String, Option<i64>, Option<i64>);

const REQUEST_TTL: i64 = 600;
const CODE_TTL: i64 = 60;
/// Per person and app: live access tokens kept (about one per device), and spent refresh tokens
/// remembered to spot reuse.
const MAX_ACCESS_PER_GRANT: i64 = 20;
const MAX_SPENT_PER_GRANT: i64 = 50;
/// Requests remembered at once; the oldest are dropped first.
const MAX_REQUESTS: usize = 10_000;

/// An authorization request waiting for the person's answer.
#[derive(Debug, Clone)]
pub struct AuthRequest {
    pub client: ClientId,
    pub redirect_uri: String,
    pub scopes: Scopes,
    pub state: String,
    pub code_challenge: String,
    pub fragment: bool,
}

/// A code the app exchanges for tokens.
#[derive(Debug, Clone)]
struct AuthCode {
    user_id: i64,
    grant_id: i64,
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    scopes: Scopes,
    expires: i64,
    used: bool,
}

/// Requests and codes live in server memory: a restart means starting the sign-in again.
#[derive(Default)]
pub struct OAuthStore {
    requests: Mutex<HashMap<String, (i64, AuthRequest)>>,
    /// Keyed by the code's SHA-256.
    codes: Mutex<HashMap<Vec<u8>, AuthCode>>,
}

impl OAuthStore {
    fn add_request(&self, r: AuthRequest) -> String {
        let id = random_secret();
        let t = now();
        let mut map = self.requests.lock().unwrap();
        map.retain(|_, (exp, _)| *exp > t);
        if map.len() >= MAX_REQUESTS
            && let Some(oldest) = map.iter().min_by_key(|(_, (exp, _))| *exp).map(|(k, _)| k.clone())
        {
            map.remove(&oldest);
        }
        map.insert(id.clone(), (t + REQUEST_TTL, r));
        id
    }

    fn request(&self, id: &str) -> Option<AuthRequest> {
        self.requests.lock().unwrap().get(id).filter(|(exp, _)| *exp > now()).map(|(_, r)| r.clone())
    }

    fn take_request(&self, id: &str) -> Option<AuthRequest> {
        let r = self.request(id);
        self.requests.lock().unwrap().remove(id);
        r
    }

    fn add_code(&self, code: AuthCode) -> String {
        let secret = random_secret();
        let t = now();
        let mut map = self.codes.lock().unwrap();
        map.retain(|_, c| c.expires > t);
        map.insert(hash(&secret), code);
        secret
    }

    /// The code, marked used. A code used before comes back with `used` set, so the caller can end
    /// the access it led to.
    fn use_code(&self, secret: &str) -> Option<AuthCode> {
        let mut map = self.codes.lock().unwrap();
        let c = map.get_mut(&hash(secret))?;
        if c.expires <= now() {
            return None;
        }
        let before = c.clone();
        c.used = true;
        Some(before)
    }
}

/// This instance's address, as `iss` and in the discovery document.
pub fn issuer(app: &AppState, headers: &HeaderMap) -> String {
    if let Some(u) = &app.public_url {
        return u.trim_end_matches('/').to_string();
    }
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("localhost");
    format!("{}://{host}", if app.secure_cookies { "https" } else { "http" })
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// An error on fluxo's own page, for requests that can't safely be sent back to the app (an
/// unusable app address or return address).
fn error_page(status: StatusCode, heading: &str, text: &str) -> Response {
    let text = format!("{} Go back to the app and try again, or tell its developer.", escape(text));
    let mut res = (status, Html(crate::error_page(heading, &text))).into_response();
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// Adds `params` to the app's redirect address, in the query or (with `response_mode=fragment`) the
/// fragment.
fn redirect_with(redirect_uri: &str, fragment: bool, params: &[(&str, &str)]) -> String {
    let Ok(mut u) = Url::parse(redirect_uri) else { return redirect_uri.to_string() };
    if fragment {
        let f = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(params).finish();
        u.set_fragment(Some(&f));
    } else {
        u.query_pairs_mut().extend_pairs(params);
    }
    u.to_string()
}

fn is_b64url(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// ---------------------------------------------------------------- step 1: GET /oauth/authorize

#[derive(Deserialize, Default)]
pub struct AuthorizeQuery {
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    scope: Option<String>,
    state: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    response_mode: Option<String>,
}

pub async fn authorize(
    State(app): State<Shared>,
    headers: HeaderMap,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Query(q): Query<AuthorizeQuery>,
) -> Response {
    const BAD: &str = "This sign-in link doesn’t work";
    if app.limits.check("authorize", &ip, 60).is_err() {
        return error_page(StatusCode::TOO_MANY_REQUESTS, "Too many requests", "Wait a minute and try again.");
    }
    // Problems with the app or where to send the answer: say so here.
    let client = match client::parse_client_id(q.client_id.as_deref().unwrap_or_default()) {
        Ok(c) => c,
        Err(msg) => return error_page(StatusCode::BAD_REQUEST, BAD, msg),
    };
    let Some(redirect_uri) = q.redirect_uri.clone() else {
        return error_page(StatusCode::BAD_REQUEST, BAD, "It doesn’t say where to send you back to (redirect_uri).");
    };
    if !client::redirect_allowed(&client, &redirect_uri) {
        let host = host_of(&client.origin);
        return error_page(
            StatusCode::BAD_REQUEST,
            BAD,
            &format!(
                "{host} can’t send you back to that address (redirect_uri). An app may only use addresses on its own site."
            ),
        );
    }
    // From here the app can be told what's wrong.
    let iss = issuer(&app, &headers);
    let fragment = match q.response_mode.as_deref() {
        None | Some("query") => false,
        Some("fragment") => true,
        Some(_) => {
            let mut params = vec![
                ("error", "invalid_request"),
                ("error_description", "response_mode must be query or fragment."),
                ("iss", iss.as_str()),
            ];
            if let Some(s) = q.state.as_deref() {
                params.push(("state", s));
            }
            return Redirect::to(&redirect_with(&redirect_uri, false, &params)).into_response();
        }
    };
    let fail = |error: &str, description: &str| {
        let mut params = vec![("error", error), ("error_description", description), ("iss", iss.as_str())];
        if let Some(s) = q.state.as_deref() {
            params.push(("state", s));
        }
        Redirect::to(&redirect_with(&redirect_uri, fragment, &params)).into_response()
    };
    if q.response_type.as_deref() != Some("code") {
        return fail("unsupported_response_type", "response_type must be code.");
    }
    let app_state = match q.state.as_deref() {
        Some(s) if !s.is_empty() && s.len() <= 500 => s.to_string(),
        _ => return fail("invalid_request", "state is required (at most 500 characters)."),
    };
    if q.code_challenge_method.as_deref() != Some("S256") {
        return fail("invalid_request", "PKCE is required: code_challenge_method=S256.");
    }
    let challenge = q.code_challenge.clone().unwrap_or_default();
    if challenge.len() != 43 || !is_b64url(&challenge) {
        return fail(
            "invalid_request",
            "code_challenge must be the base64url SHA-256 of the code verifier (43 characters).",
        );
    }
    let scopes = match Scopes::parse(q.scope.as_deref().unwrap_or_default()) {
        Ok(s) if !s.is_empty() => s,
        Ok(_) => return fail("invalid_scope", "Ask for at least one scope."),
        Err(unknown) => return fail("invalid_scope", &format!("Unknown scope: {unknown}.")),
    };
    let id = app.oauth.add_request(AuthRequest {
        client,
        redirect_uri,
        scopes,
        state: app_state,
        code_challenge: challenge,
        fragment,
    });
    Redirect::to(&format!("/authorize/{id}")).into_response()
}

// ---------------------------------------------------------------- step 2: the consent page

#[derive(Template)]
#[template(path = "authorize.html")]
struct ConsentPage<'a> {
    theme: &'a str,
    nav: &'a str,
    csrf: &'a str,
    username: &'a str,
    initials: String,
    focus_count: usize,
    request: &'a str,
    host: String,
    local: bool,
    read: Vec<ScopeInfo>,
    change: Vec<ScopeInfo>,
    needs_code: bool,
    error: Option<&'static str>,
}

#[derive(Template)]
#[template(path = "message.html")]
struct GonePage<'a> {
    theme: &'a str,
    heading: &'a str,
    text: &'a str,
}

fn expired() -> Response {
    let page = GonePage {
        theme: "system",
        heading: "This request has expired",
        text: "It was already answered, or it's more than 10 minutes old. Go back to the app and start again.",
    };
    (StatusCode::NOT_FOUND, Html(page.render().unwrap_or_default())).into_response()
}

pub async fn consent_page(State(app): State<Shared>, jar: CookieJar, Path(rid): Path<String>) -> Result<Response> {
    let Some(r) = app.oauth.request(&rid) else { return Ok(expired()) };
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        // Signed out: sign in first, then come back here.
        Err(_) => {
            let jar = jar.add(crate::session::next_cookie(&format!("/authorize/{rid}"), app.secure_cookies));
            return Ok((jar, Redirect::to("/login")).into_response());
        }
    };
    render_consent(&app, &ctx, &rid, &r, None).await
}

async fn render_consent(
    app: &AppState,
    ctx: &crate::Ctx,
    rid: &str,
    r: &AuthRequest,
    error: Option<&'static str>,
) -> Result<Response> {
    let infos = r.scopes.infos();
    let needs_code =
        sqlx::query_scalar!("SELECT totp_enabled FROM users WHERE id = ?", ctx.user_id).fetch_one(&app.db).await? != 0;
    let page = ConsentPage {
        theme: &ctx.theme,
        nav: "",
        csrf: &ctx.session.csrf_token,
        username: &ctx.username,
        initials: crate::initials(&ctx.username),
        focus_count: crate::updates::badge(&app.db, ctx.user_id).await?,
        request: rid,
        host: host_of(&r.client.origin),
        local: r.client.local,
        read: infos.iter().filter(|i| !i.change).cloned().collect(),
        change: infos.into_iter().filter(|i| i.change).collect(),
        needs_code,
        error,
    };
    let mut res = Html(page.render()?).into_response();
    let h = res.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // The answer redirects to the app: browsers hold that redirect to the page's form-action.
    let csp = crate::CSP.replace("form-action 'self'", &format!("form-action 'self' {}", r.client.origin));
    if let Ok(v) = HeaderValue::from_str(&csp) {
        h.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    Ok(res)
}

#[derive(Deserialize)]
pub struct ConsentForm {
    csrf: String,
    answer: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    code: String,
}

pub async fn consent_answer(
    State(app): State<Shared>,
    jar: CookieJar,
    headers: HeaderMap,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Path(rid): Path<String>,
    Form(f): Form<ConsentForm>,
) -> Result<Response> {
    let ctx = match require_user(&app, &jar).await? {
        Ok(c) => c,
        Err(r) => return Ok(r),
    };
    if !ctx.csrf_ok(&f.csrf) {
        return Ok(crate::forbidden());
    }
    let Some(r) = app.oauth.request(&rid) else { return Ok(expired()) };
    let iss = issuer(&app, &headers);
    match f.answer.as_str() {
        "deny" => {
            app.oauth.take_request(&rid);
            let to = redirect_with(
                &r.redirect_uri,
                r.fragment,
                &[
                    ("error", "access_denied"),
                    ("error_description", "The person didn't allow it."),
                    ("state", &r.state),
                    ("iss", &iss),
                ],
            );
            Ok(Redirect::to(&to).into_response())
        }
        // Use another account: sign out, then come back here after signing in.
        "switch" => {
            crate::session::end(&app.db, &ctx.session).await?;
            let jar = crate::session::clear_cookie(jar)
                .add(crate::session::next_cookie(&format!("/authorize/{rid}"), app.secure_cookies));
            Ok((jar, Redirect::to("/login")).into_response())
        }
        "allow" => {
            if let Some(e) = super::manage::confirm(&app, &ctx, &ip, &f.password, &f.code).await? {
                return render_consent(&app, &ctx, &rid, &r, Some(e)).await;
            }
            let Some(r) = app.oauth.take_request(&rid) else { return Ok(expired()) };
            let grant_id = connect(&app, ctx.user_id, &r).await?;
            let code = app.oauth.add_code(AuthCode {
                user_id: ctx.user_id,
                grant_id,
                client_id: r.client.id.clone(),
                redirect_uri: r.redirect_uri.clone(),
                code_challenge: r.code_challenge.clone(),
                scopes: r.scopes.clone(),
                expires: now() + CODE_TTL,
                used: false,
            });
            let to = redirect_with(&r.redirect_uri, r.fragment, &[("code", &code), ("state", &r.state), ("iss", &iss)]);
            Ok(Redirect::to(&to).into_response())
        }
        _ => Ok(crate::forbidden()),
    }
}

/// Records the app and the person's permission for it (adding what it asked for to what it had).
async fn connect(app: &AppState, user_id: i64, r: &AuthRequest) -> Result<i64> {
    let mut tx = app.db.begin().await?;
    let t = now();
    sqlx::query("INSERT INTO oauth_clients (id, origin, first_seen) VALUES (?, ?, ?) ON CONFLICT(id) DO NOTHING")
        .bind(&r.client.id)
        .bind(&r.client.origin)
        .bind(t)
        .execute(&mut *tx)
        .await?;
    let existing: Option<(i64, String)> =
        sqlx::query_as("SELECT id, scopes FROM oauth_grants WHERE user_id = ? AND client_id = ?")
            .bind(user_id)
            .bind(&r.client.id)
            .fetch_optional(&mut *tx)
            .await?;
    let grant_id = match existing {
        Some((gid, scopes)) => {
            let all = Scopes::stored(&scopes).union(&r.scopes);
            sqlx::query("UPDATE oauth_grants SET scopes = ? WHERE id = ?")
                .bind(all.to_string())
                .bind(gid)
                .execute(&mut *tx)
                .await?;
            gid
        }
        None => {
            let gid = fresh_id();
            sqlx::query("INSERT INTO oauth_grants (id, user_id, client_id, scopes, created_at) VALUES (?, ?, ?, ?, ?)")
                .bind(gid)
                .bind(user_id)
                .bind(&r.client.id)
                .bind(r.scopes.to_string())
                .bind(t)
                .execute(&mut *tx)
                .await?;
            gid
        }
    };
    tx.commit().await?;
    Ok(grant_id)
}

// ---------------------------------------------------------------- step 3: /oauth/token, /oauth/revoke

/// An OAuth error answer (RFC 6749 §5.2).
pub struct OAuthError {
    status: StatusCode,
    error: &'static str,
    description: String,
}

impl OAuthError {
    fn new(error: &'static str, description: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, error, description: description.into() }
    }
}

impl From<sqlx::Error> for OAuthError {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!(error = %e, "oauth");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            error: "server_error",
            description: "Something went wrong on the server.".into(),
        }
    }
}

impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        let mut res =
            (self.status, Json(json!({ "error": self.error, "error_description": self.description }))).into_response();
        res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        res
    }
}

fn slow_down() -> OAuthError {
    OAuthError {
        status: StatusCode::TOO_MANY_REQUESTS,
        error: "slow_down",
        description: "Too many requests. Wait a minute and try again.".into(),
    }
}

fn pkce_matches(verifier: &str, challenge: &str) -> bool {
    let ok_chars = verifier.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b));
    (43..=128).contains(&verifier.len())
        && ok_chars
        && URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) == challenge
}

/// Issues an access and a refresh token for a grant, and clears the grant's expired tokens.
async fn issue(
    conn: &mut SqliteConnection,
    user_id: i64,
    grant_id: i64,
    scopes: &Scopes,
) -> sqlx::Result<serde_json::Value> {
    let t = now();
    sqlx::query("DELETE FROM api_tokens WHERE grant_id = ? AND expires_at <= ?")
        .bind(grant_id)
        .bind(t)
        .execute(&mut *conn)
        .await?;
    // An app that refreshes very often mustn't pile up rows: keep its newest live access tokens, and
    // the newest spent refresh tokens (kept to spot reuse).
    for (sql, keep) in [
        (
            "DELETE FROM api_tokens WHERE grant_id = ?1 AND kind = 'access' AND id NOT IN (
                 SELECT id FROM api_tokens WHERE grant_id = ?1 AND kind = 'access' ORDER BY created_at DESC, id LIMIT ?2)",
            MAX_ACCESS_PER_GRANT - 1,
        ),
        (
            "DELETE FROM api_tokens WHERE grant_id = ?1 AND kind = 'refresh' AND used_at IS NOT NULL AND id NOT IN (
                 SELECT id FROM api_tokens WHERE grant_id = ?1 AND kind = 'refresh' AND used_at IS NOT NULL
                 ORDER BY used_at DESC, id LIMIT ?2)",
            MAX_SPENT_PER_GRANT,
        ),
    ] {
        sqlx::query(sql).bind(grant_id).bind(keep).execute(&mut *conn).await?;
    }
    let new =
        |kind, life| NewToken { user_id, kind, grant_id: Some(grant_id), name: "", scopes, expires_at: Some(t + life) };
    let (_, access) = token::insert(&mut *conn, new(Kind::Access, ACCESS_LIFETIME)).await?;
    let (_, refresh) = token::insert(&mut *conn, new(Kind::Refresh, REFRESH_LIFETIME)).await?;
    Ok(json!({
        "access_token": access,
        "token_type": "Bearer",
        "expires_in": ACCESS_LIFETIME,
        "refresh_token": refresh,
        "scope": scopes.to_string(),
    }))
}

/// Ends an app's access for one person: the grant and all its tokens.
async fn end_grant(conn: &mut SqliteConnection, grant_id: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM oauth_grants WHERE id = ?").bind(grant_id).execute(conn).await?;
    Ok(())
}

fn field<'a>(f: &'a HashMap<String, String>, name: &str) -> std::result::Result<&'a str, OAuthError> {
    f.get(name)
        .map(String::as_str)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| OAuthError::new("invalid_request", format!("{name} is required.")))
}

fn no_store(v: serde_json::Value) -> Response {
    let mut res = Json(v).into_response();
    let h = res.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    res
}

pub async fn token(
    State(app): State<Shared>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Form(f): Form<HashMap<String, String>>,
) -> std::result::Result<Response, OAuthError> {
    app.limits.check("token", &ip, 60).map_err(|_| slow_down())?;
    if f.contains_key("client_secret") {
        return Err(OAuthError {
            status: StatusCode::UNAUTHORIZED,
            error: "invalid_client",
            description: "fluxo's apps have no secrets: send client_id and the PKCE code_verifier.".into(),
        });
    }
    let client_id = field(&f, "client_id")?;
    let out = match field(&f, "grant_type")? {
        "authorization_code" => {
            let code = field(&f, "code")?;
            let redirect_uri = field(&f, "redirect_uri")?;
            let verifier = field(&f, "code_verifier")?;
            let bad = || OAuthError::new("invalid_grant", "The code isn't valid. It may have expired or been used.");
            let c = app.oauth.use_code(code).ok_or_else(bad)?;
            if c.used {
                // A code used twice: someone else may have it. End the access it led to (RFC 6749
                // §10.5).
                let mut conn = app.db.acquire().await?;
                end_grant(&mut conn, c.grant_id).await?;
                return Err(bad());
            }
            if c.client_id != client_id || c.redirect_uri != redirect_uri {
                return Err(bad());
            }
            if !pkce_matches(verifier, &c.code_challenge) {
                return Err(OAuthError::new("invalid_grant", "The code_verifier doesn't match the code_challenge."));
            }
            let mut tx = app.db.begin().await?;
            let live: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM oauth_grants g JOIN users u ON u.id = g.user_id
                 WHERE g.id = ? AND g.user_id = ? AND u.deleted_at IS NULL AND u.must_reset_password = 0)",
            )
            .bind(c.grant_id)
            .bind(c.user_id)
            .fetch_one(&mut *tx)
            .await?;
            if !live {
                return Err(bad());
            }
            let out = issue(&mut tx, c.user_id, c.grant_id, &c.scopes).await?;
            tx.commit().await?;
            out
        }
        "refresh_token" => {
            let secret = field(&f, "refresh_token")?;
            let bad = || OAuthError::new("invalid_grant", "The refresh token isn't valid. Sign in again.");
            let mut tx = app.db.begin().await?;
            let row: Option<RefreshRow> = sqlx::query_as(
                "SELECT id, user_id, grant_id, scopes, expires_at, used_at FROM api_tokens
                 WHERE token_hash = ? AND kind = 'refresh'",
            )
            .bind(hash(secret))
            .fetch_optional(&mut *tx)
            .await?;
            let Some((id, user_id, grant_id, scopes, expires_at, used_at)) = row else { return Err(bad()) };
            let (owner, usable): (String, bool) = sqlx::query_as(
                "SELECT g.client_id, u.deleted_at IS NULL AND u.must_reset_password = 0 FROM oauth_grants g
                 JOIN users u ON u.id = g.user_id WHERE g.id = ?",
            )
            .bind(grant_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(bad)?;
            if owner != client_id {
                return Err(bad());
            }
            if used_at.is_some() {
                // A refresh token used twice: it was copied. End the access.
                end_grant(&mut tx, grant_id).await?;
                tx.commit().await?;
                return Err(bad());
            }
            if !usable || expires_at.is_some_and(|e| e <= now()) {
                return Err(bad());
            }
            let granted = Scopes::stored(&scopes);
            let scopes = match f.get("scope").filter(|s| !s.trim().is_empty()) {
                Some(s) => {
                    let asked = Scopes::parse(s)
                        .map_err(|u| OAuthError::new("invalid_scope", format!("Unknown scope: {u}.")))?;
                    if !asked.is_subset(&granted) {
                        return Err(OAuthError::new(
                            "invalid_scope",
                            "A refresh can only ask for scopes already allowed.",
                        ));
                    }
                    asked
                }
                None => granted,
            };
            let n = sqlx::query("UPDATE api_tokens SET used_at = ? WHERE id = ? AND used_at IS NULL")
                .bind(now())
                .bind(id)
                .execute(&mut *tx)
                .await?
                .rows_affected();
            if n != 1 {
                return Err(bad());
            }
            let out = issue(&mut tx, user_id, grant_id, &scopes).await?;
            tx.commit().await?;
            out
        }
        _ => {
            return Err(OAuthError::new(
                "unsupported_grant_type",
                "grant_type must be authorization_code or refresh_token.",
            ));
        }
    };
    Ok(no_store(out))
}

/// Revokes a token (RFC 7009). Always answers 200, whether or not the token was known. A refresh
/// token ends the app's access for that person; an access token ends only itself; a personal token
/// presented here ends itself, so whoever finds a leaked one can end it.
pub async fn revoke(
    State(app): State<Shared>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    Form(f): Form<HashMap<String, String>>,
) -> std::result::Result<Response, OAuthError> {
    app.limits.check("token", &ip, 60).map_err(|_| slow_down())?;
    let secret = field(&f, "token")?;
    let mut tx = app.db.begin().await?;
    let row: Option<(i64, String, Option<i64>)> =
        sqlx::query_as("SELECT id, kind, grant_id FROM api_tokens WHERE token_hash = ?")
            .bind(hash(secret))
            .fetch_optional(&mut *tx)
            .await?;
    if let Some((id, kind, grant_id)) = row {
        let owner: Option<String> = match grant_id {
            Some(g) => {
                sqlx::query_scalar("SELECT client_id FROM oauth_grants WHERE id = ?")
                    .bind(g)
                    .fetch_optional(&mut *tx)
                    .await?
            }
            None => None,
        };
        // An app's tokens are revoked only by that app.
        let ours = owner.is_none() || f.get("client_id") == owner.as_ref();
        match (kind.as_str(), grant_id) {
            ("refresh", Some(g)) if ours => end_grant(&mut tx, g).await?,
            _ if ours => {
                sqlx::query("DELETE FROM api_tokens WHERE id = ?").bind(id).execute(&mut *tx).await?;
            }
            _ => {}
        }
    }
    tx.commit().await?;
    Ok(no_store(json!({})))
}

/// `GET /.well-known/oauth-authorization-server` (RFC 8414).
pub async fn metadata(State(app): State<Shared>, headers: HeaderMap) -> Response {
    let iss = issuer(&app, &headers);
    let mut res = Json(json!({
        "issuer": iss,
        "authorization_endpoint": format!("{iss}/oauth/authorize"),
        "token_endpoint": format!("{iss}/oauth/token"),
        "revocation_endpoint": format!("{iss}/oauth/revoke"),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query", "fragment"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": super::scope::ALL.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
        "authorization_response_iss_parameter_supported": true,
        "service_documentation": "https://github.com/rri/fluxo/blob/main/docs/api.md",
    }))
    .into_response();
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=3600"));
    res
}

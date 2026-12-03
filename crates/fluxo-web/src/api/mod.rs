//! Access for other programs (docs/api.md): personal access tokens, apps connected through "Sign in
//! with fluxo" (OAuth 2.1 with PKCE), and the API at `/api/v1`.

pub mod client;
pub mod error;
pub mod limits;
pub mod manage;
pub mod oauth;
pub mod scope;
pub mod token;
pub mod v1;

use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Paths other programs call from any origin. They never read cookies, so CORS allows every origin,
/// without credentials (API6).
pub fn is_open_to_other_origins(path: &str) -> bool {
    path.starts_with("/api/v1/")
        || path == "/api/v1"
        || matches!(path, "/oauth/token" | "/oauth/revoke" | "/.well-known/oauth-authorization-server")
}

/// Middleware: CORS for [`is_open_to_other_origins`] paths (a preflight answers at once); nothing
/// for any other path, so the cookie-authenticated pages stay same-origin.
pub async fn cors(req: Request, next: Next) -> Response {
    if !is_open_to_other_origins(req.uri().path()) {
        return next.run(req).await;
    }
    let mut res =
        if req.method() == Method::OPTIONS { StatusCode::NO_CONTENT.into_response() } else { next.run(req).await };
    let h = res.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE"));
    h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("authorization, content-type"));
    h.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("www-authenticate, retry-after"));
    h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    res
}

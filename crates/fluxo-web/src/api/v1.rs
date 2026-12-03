//! The API, `/api/v1` (API3), for bearer tokens only: cookies are never read, so any origin may call
//! it. Reads build JSON from the same data the pages show. Writes run the website's own form
//! handler, in-process, as the token's owner (a session that lives only for that request), so they
//! follow exactly the same validation, permissions and side effects (history, Updates, forecasts),
//! and can't do anything the website can't. A refused write answers the message the website shows.

use std::collections::{HashMap, HashSet};

use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::error::{ApiError, ApiResult};
use super::token::TokenAuth;
use crate::session::{ACTING, Session};
use crate::store::{self, Id, Space, World};
use crate::{Shared, now};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/profile", get(profile))
        // goals and tasks
        .route("/goals", get(list_goals).post(create_goal))
        .route("/goals/{id}", get(get_goal).patch(edit_goal))
        .route("/goals/{id}/steps", post(add_step))
        .route("/goals/{id}/shares", post(share_goal))
        .route("/goals/{id}/move", post(move_goal))
        .route("/tasks", get(list_tasks))
        .route("/tasks/{id}", get(get_task).patch(edit_task))
        .route("/tasks/{id}/start", post(start_task))
        .route("/items/{id}/feeds/{goal}", put(feed).delete(unfeed))
        .route("/items/{id}/feeds/{goal}/home", post(make_home))
        .route("/items/{id}/needs/{other}", put(need).delete(unneed))
        .route("/items/{id}/risks", get(list_risks).post(add_risk))
        .route("/items/{id}/archive", post(archive))
        .route("/items/{id}/restore", post(restore))
        .route("/items/{id}/claim", post(claim))
        .route("/items/{id}/history", get(history))
        .route("/risks/{id}", axum::routing::patch(edit_risk).delete(remove_risk))
        // people, offers and shares
        .route("/items/{id}/people", get(list_people).post(invite_person))
        .route("/items/{id}/people/{user}", axum::routing::patch(change_role).delete(remove_person))
        .route("/items/{id}/watch", post(watch))
        .route("/items/{id}/leave", post(leave_item))
        .route("/items/{id}/transfer", post(offer_ownership).delete(cancel_ownership))
        .route("/invitations", get(list_invitations))
        .route("/invitations/{id}", post(answer_invitation))
        .route("/transfers", get(list_transfers))
        .route("/transfers/{id}", post(answer_transfer))
        .route("/shares/{id}", delete(stop_share))
        // teams
        .route("/teams", get(list_teams).post(create_team))
        .route("/teams/{id}", get(get_team).patch(rename_team))
        .route("/teams/{id}/links", post(make_link))
        .route("/teams/{id}/links/{invite}", delete(revoke_link))
        .route("/teams/{id}/members/{user}", delete(remove_member))
        .route("/teams/{id}/leave", post(leave_team))
        .route("/teams/{id}/managers", post(offer_manager))
        .route("/teams/{id}/managers/offers/{user}", delete(cancel_manager_offer))
        .route("/teams/{id}/managers/step-down", post(step_down))
        .route("/teams/{id}/managers/claim", post(claim_manager))
        .route("/teams/{id}/policy", put(set_policy))
        .route("/teams/{id}/moves", post(propose_move))
        .route("/moves/{id}", post(answer_move))
        .route("/manager-offers/{id}", post(answer_manager_offer))
        .route("/team-links/{token}", post(answer_link))
        // Focus and Updates
        .route("/focus", get(focus))
        .route("/updates", get(updates))
        .route("/updates/read", post(mark_read))
        .route("/focus/snooze", post(snooze))
        // working calendar
        .route("/calendar", get(calendar).put(set_calendar))
        .route("/calendar/days-off", post(add_days_off).delete(remove_days_off))
        .route("/", get(index))
        .fallback(not_found)
        .method_not_allowed_fallback(wrong_method)
        .layer(axum::middleware::from_fn(private))
}

/// Every answer holds someone's data: never cached anywhere.
async fn private(req: Request<Body>, next: axum::middleware::Next) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut().insert(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    res
}

async fn wrong_method() -> ApiError {
    ApiError::new(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed", "That method isn’t used here. See docs/api.md.")
}

/// `GET /api/v1`: where the documentation is, and what a token may ask for. No token needed.
async fn index() -> Json<Value> {
    Json(json!({
        "documentation": "https://github.com/rri/fluxo/blob/main/docs/api.md",
        "authorization_server": "/.well-known/oauth-authorization-server",
        "scopes": super::scope::ALL.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
    }))
}

async fn not_found() -> ApiError {
    ApiError::not_found("No such API endpoint. See docs/api.md.")
}

fn no_item() -> ApiError {
    ApiError::not_found("No such goal or task, or you can't see it.")
}

// ---------------------------------------------------------------- the request body

/// A JSON body: an object, or nothing (as `{}`).
pub struct JsonBody(Value);

impl<S: Send + Sync> axum::extract::FromRequest<S> for JsonBody {
    type Rejection = ApiError;
    async fn from_request(req: Request<Body>, state: &S) -> Result<Self, ApiError> {
        let bytes = Bytes::from_request(req, state)
            .await
            .map_err(|_| ApiError::bad_request("body", "The request body couldn't be read."))?;
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(JsonBody(json!({})));
        }
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(v @ Value::Object(_)) => Ok(JsonBody(v)),
            _ => Err(ApiError::bad_request("body", "Send a JSON object (Content-Type: application/json).")),
        }
    }
}

/// What a body field may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    /// A number, or one written in a string.
    Number,
    Bool,
    /// An ID: a whole number, or digits in a string (IDs can be too long for some JSON readers).
    Id,
    IdOrNull,
    /// `[min, max]`, two numbers.
    Range,
    RangeOrNull,
    /// Days of the week, 0 (Monday) to 6.
    Weekdays,
    Object,
}

impl Kind {
    fn accepts(self, v: &Value) -> bool {
        let id = |v: &Value| v.as_i64().is_some() || v.as_str().is_some_and(|s| s.parse::<Id>().is_ok());
        let range = |v: &Value| v.as_array().is_some_and(|a| a.len() == 2 && a.iter().all(Value::is_number));
        match self {
            Kind::Text => v.is_string(),
            Kind::Number => {
                v.is_number() || v.as_str().is_some_and(|s| s.trim().parse::<f64>().is_ok_and(f64::is_finite))
            }
            Kind::Bool => v.is_boolean(),
            Kind::Id => id(v),
            Kind::IdOrNull => v.is_null() || id(v),
            Kind::Range => range(v),
            Kind::RangeOrNull => v.is_null() || range(v),
            Kind::Weekdays => {
                v.as_array().is_some_and(|a| a.iter().all(|d| d.as_i64().is_some_and(|d| (0..7).contains(&d))))
            }
            Kind::Object => v.is_object(),
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Number => "a number",
            Kind::Bool => "true or false",
            Kind::Id => "an ID",
            Kind::IdOrNull => "an ID or null",
            Kind::Range => "[min, max]",
            Kind::RangeOrNull => "[min, max] or null",
            Kind::Weekdays => "a list of days, 0 (Monday) to 6",
            Kind::Object => "an object",
        }
    }
}

/// Refuses a body with a field this endpoint doesn't take, or a field of the wrong type, so a typo
/// or a wrong type is an error, never a change that quietly doesn't happen.
fn expect(b: &Value, fields: &[(&str, Kind)]) -> ApiResult<()> {
    let Value::Object(m) = b else { return Ok(()) };
    for (k, v) in m {
        let Some(&(_, kind)) = fields.iter().find(|(n, _)| n == k) else {
            let known: Vec<&str> = fields.iter().map(|(n, _)| *n).collect();
            return Err(ApiError::bad_request(
                k.clone(),
                format!("There’s no field {k} here. This takes: {}.", known.join(", ")),
            ));
        };
        if !kind.accepts(v) {
            return Err(ApiError::bad_request(k.clone(), format!("{k} is {}.", kind.describe())));
        }
    }
    Ok(())
}

/// Like [`expect`], for an object nested in the body (`rows.<relation>`, `limits`): every key in
/// `keys`, each true or false.
fn expect_flags(v: &Value, path: &str, keys: &[&str]) -> ApiResult<()> {
    let Some(m) = v.as_object() else {
        return Err(ApiError::bad_request(path.to_string(), format!("{path} is an object.")));
    };
    for (k, x) in m {
        if !keys.contains(&k.as_str()) {
            return Err(ApiError::bad_request(
                format!("{path}.{k}"),
                format!("There’s no field {path}.{k}. It takes: {}.", keys.join(", ")),
            ));
        }
        if !x.is_boolean() {
            return Err(ApiError::bad_request(format!("{path}.{k}"), format!("{path}.{k} is true or false.")));
        }
    }
    Ok(())
}

/// A field as text: strings as they are, numbers and booleans written out, null and missing as None.
fn text(v: &Value, k: &str) -> Option<String> {
    match v.get(k)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn flag(v: &Value, k: &str) -> ApiResult<Option<bool>> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        _ => Err(ApiError::bad_request(k.to_string(), format!("{k} is true or false."))),
    }
}

fn id(v: &Value, k: &str) -> ApiResult<Id> {
    v.get(k)
        .and_then(|x| x.as_i64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
        .ok_or_else(|| ApiError::bad_request(k.to_string(), format!("{k} is required: an ID.")))
}

// ---------------------------------------------------------------- writing: the website's own forms

/// What a form handler did, when it was accepted.
struct Posted {
    /// Where the website would go next (it names a new goal's ID).
    location: Option<String>,
    /// The session the post ran in: one-time values the website shows next are kept under it.
    session: Session,
}

/// Runs a website form post as the token's owner and turns its answer into the API's.
async fn post_form(
    app: &Shared,
    auth: &TokenAuth,
    host: &HeaderMap,
    path: &str,
    fields: &[(&str, String)],
) -> ApiResult<Posted> {
    let session = Session::acting(auth.user_id);
    let body = {
        let mut b = url::form_urlencoded::Serializer::new(String::new());
        b.append_pair("csrf", &session.csrf_token);
        for (k, v) in fields {
            b.append_pair(k, v);
        }
        b.finish()
    };
    let mut req = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    // Links the website makes (team invitations) name the address the API was called at.
    if let Some(h) = host.get(header::HOST) {
        req = req.header(header::HOST, h);
    }
    let req = req.body(Body::from(body)).map_err(ApiError::internal)?;
    let router = crate::router(app.clone());
    let res =
        ACTING.scope(session.clone(), async move { router.oneshot(req).await }).await.map_err(ApiError::internal)?;
    answer(res, session).await
}

async fn answer(res: Response, session: Session) -> ApiResult<Posted> {
    let status = res.status();
    let location = res.headers().get(header::LOCATION).and_then(|l| l.to_str().ok()).map(str::to_string);
    if status.is_redirection() {
        let to = location.clone().unwrap_or_default();
        if let Some(code) = query_param(&to, "error") {
            return Err(ApiError::bad_request(code.clone(), message(&code)));
        }
        if to == "/login" || to == "/reset-password" {
            return Err(ApiError::internal("acting session was refused"));
        }
        return Ok(Posted { location, session });
    }
    match status {
        StatusCode::OK => {
            let bytes = axum::body::to_bytes(res.into_body(), 4 << 20).await.map_err(ApiError::internal)?;
            match alert(&String::from_utf8_lossy(&bytes)) {
                Some(m) => Err(ApiError::bad_request("invalid", m)),
                None => Ok(Posted { location: None, session }),
            }
        }
        StatusCode::FORBIDDEN => Err(ApiError::forbidden("You can't do that.")),
        StatusCode::NOT_FOUND => Err(ApiError::not_found("Not found, or you can't see it.")),
        s => Err(ApiError::internal(format!("form answered {s}"))),
    }
}

fn query_param(location: &str, key: &str) -> Option<String> {
    let q = location.split_once('?')?.1;
    let q = q.split('#').next().unwrap_or("");
    url::form_urlencoded::parse(q.as_bytes()).find(|(k, _)| k == key).map(|(_, v)| v.into_owned())
}

/// The message the website shows for an error key.
fn message(code: &str) -> String {
    crate::views::error_text(Some(code))
        .or_else(|| crate::teams::error_text(Some(code)))
        .map(str::to_string)
        .or_else(|| crate::settings::error_message(code))
        .unwrap_or_else(|| format!("That wasn’t accepted ({code})."))
}

/// The text of the error a page shows (`role="alert"`), if any.
fn alert(html: &str) -> Option<String> {
    let start = html.find("role=\"alert\">")? + "role=\"alert\">".len();
    let rest = &html[start..];
    let inner = &rest[..rest.find("</p>").unwrap_or(rest.len())];
    let mut out = String::new();
    let mut tag = false;
    for c in inner.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&#34;", "\"")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    Some(out.trim().to_string())
}

/// The ID after `/goals/` (or another prefix) in a location.
fn id_in(location: &Option<String>, prefix: &str) -> Option<Id> {
    location.as_deref()?.strip_prefix(prefix)?.split(['?', '#', '/']).next()?.parse().ok()
}

/// 201, with `Location` naming the new thing in the API.
fn created(location: String, v: Value) -> Response {
    let mut res = (StatusCode::CREATED, Json(v)).into_response();
    if let Ok(l) = axum::http::HeaderValue::from_str(&location) {
        res.headers_mut().insert(header::LOCATION, l);
    }
    res
}

fn ok() -> Json<Value> {
    Json(json!({ "ok": true }))
}

// ---------------------------------------------------------------- reading: what the pages show

struct Seen {
    world: World,
    names: HashMap<Id, String>,
    labels: HashMap<Space, String>,
    visible: HashSet<Id>,
}

async fn seen(app: &Shared, user: Id) -> ApiResult<Seen> {
    let world = World::load(&app.db, user).await?;
    let names = store::usernames(&app.db).await?;
    let labels = crate::teams::space_labels(&app.db, &world).await?;
    let visible = world.nodes.keys().copied().filter(|id| world.access(user, *id).can_read()).collect();
    Ok(Seen { world, names, labels, visible })
}

fn access_label(a: fluxo_core::access::Access) -> &'static str {
    use fluxo_core::access::Access;
    match a {
        Access::Own => "owner",
        Access::Contribute => "contributor",
        Access::Watch => "watcher",
        Access::Read => "reader",
        Access::None => "none",
    }
}

/// A goal or task, as the export writes it (S5), with the person's access to it.
fn item(s: &Seen, user: Id, id: Id) -> Value {
    let (w, n) = (&s.world, &s.world.nodes[&id]);
    // Another team's shared goal: its people aren't named (T3).
    let foreign = !w.owns_space(n.space);
    let name = |u: Option<Id>| if foreign { None } else { u.and_then(|u| s.names.get(&u).cloned()) };
    let space = match n.space {
        Space::Team(t) if !foreign => json!({ "team": t, "name": s.labels.get(&n.space) }),
        // The pages' label is "Shared from <team>": the API gives the team's name alone.
        Space::Team(_) => {
            let label = s.labels.get(&n.space).map(String::as_str).unwrap_or_default();
            json!({ "shared_from": label.strip_prefix("Shared from ").unwrap_or(label) })
        }
        Space::Personal(_) => json!({ "personal": true }),
    };
    json!({
        "id": n.id,
        "kind": n.kind,
        "title": n.title,
        "what": n.what,
        "why": n.why,
        "space": space,
        "access": access_label(w.access(user, id)),
        "owner": name(n.owner_id),
        "home_goal": n.home_parent_id.filter(|p| s.visible.contains(p)),
        "feeds": w.parents.get(&id).map(|ps| ps.iter().filter(|p| s.visible.contains(p)).collect::<Vec<_>>()).unwrap_or_default(),
        "needs": w.needs_of(id).iter().filter(|d| s.visible.contains(d)).collect::<Vec<_>>(),
        "steps": if n.is_goal() { w.children_of(id).iter().filter(|k| s.visible.contains(&k.id)).map(|k| k.id).collect::<Vec<_>>() } else { vec![] },
        "coverage": n.coverage,
        "rough_size_days": n.size.map(|z| [z.0, z.1]),
        "clarity": n.clarity,
        "estimate_days": n.estimate_days,
        "remaining_days": n.remaining_days,
        "status": if n.is_goal() { None } else { Some(&n.status) },
        "started_at": n.started_at,
        "achieved_at": n.achieved_at,
        "private": w.is_private(id),
        "archived_at": n.archived_at,
        "created_at": n.created_at,
    })
}

/// The forecast for a goal (dates in its owner's working calendar) or a task.
fn forecast_of(
    s: &Seen,
    f: &crate::forecast::View,
    cals: &HashMap<Id, fluxo_core::calendar::Calendar>,
    id: Id,
) -> Value {
    let n = &s.world.nodes[&id];
    if n.is_goal() && (n.achieved_at.is_some() || n.coverage.as_deref() == Some("low")) {
        return json!({ "nebulous": n.achieved_at.is_none() });
    }
    let Some(nf) = f.get(&id) else { return Value::Null };
    let cal = n.owner_id.or(Some(s.world.viewer)).and_then(|o| cals.get(&o).cloned()).unwrap_or_default();
    let t = now();
    let mut out = json!({
        "p50_days": nf.p50,
        "p85_days": nf.p85,
        "p50": cal.finish_date(t, nf.p50).to_string(),
        "p85": cal.finish_date(t, nf.p85).to_string(),
    });
    if n.is_goal() {
        let crit: serde_json::Map<String, Value> = nf
            .criticality
            .iter()
            .filter(|(k, _)| s.visible.contains(k))
            .map(|(k, c)| (k.to_string(), json!(((*c as f64) * 100.0).round() / 100.0)))
            .collect();
        out["criticality"] = Value::Object(crit);
    }
    out
}

async fn risks_json(app: &Shared, id: Id) -> ApiResult<Vec<Value>> {
    Ok(store::risks(&app.db, id)
        .await?
        .into_iter()
        .map(|r| json!({ "id": r.id, "title": r.title, "likelihood_pct": r.likelihood, "likelihood_history_pct": r.history, "impact_days": [r.min, r.max] }))
        .collect())
}

/// One goal or task, in full: the item, its forecast and its risks.
async fn full_item(app: &Shared, auth: &TokenAuth, id: Id, kind: &str) -> ApiResult<Value> {
    let s = seen(app, auth.user_id).await?;
    if !s.visible.contains(&id) || s.world.nodes[&id].kind != kind {
        return Err(no_item());
    }
    let f = crate::forecast::current(app, &s.world).await?;
    let cals = crate::forecast::calendars(&app.db, &s.world).await?;
    let mut v = item(&s, auth.user_id, id);
    v["forecast"] = forecast_of(&s, &f, &cals, id);
    v["risks"] = json!(risks_json(app, id).await?);
    Ok(v)
}

async fn profile(State(app): State<Shared>, auth: TokenAuth) -> ApiResult<Json<Value>> {
    auth.require("profile:read")?;
    let display: Option<String> =
        sqlx::query_scalar("SELECT display_name FROM users WHERE id = ?").bind(auth.user_id).fetch_one(&app.db).await?;
    Ok(Json(json!({ "id": auth.user_id, "username": auth.username, "display_name": display.unwrap_or_default() })))
}

/// `?archived=true`, `?limit=` (1–200, 50 by default) and `?after=` (the `next` of the page before).
#[derive(Deserialize, Default)]
struct ListQuery {
    archived: Option<String>,
    limit: Option<String>,
    after: Option<String>,
}

/// A list's order is when each was made, then ID; a cursor names the last one shown.
fn cursor(n: &store::Node) -> String {
    format!("{}.{}", n.created_at, n.id)
}

async fn list_items(app: &Shared, auth: &TokenAuth, kind: &str, q: ListQuery) -> ApiResult<Value> {
    let archived = match q.archived.as_deref() {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => return Err(ApiError::bad_request("archived", "archived is true or false.")),
    };
    let limit = match q.limit.as_deref().map(str::parse::<usize>) {
        None => 50,
        Some(Ok(n)) if (1..=200).contains(&n) => n,
        Some(_) => return Err(ApiError::bad_request("limit", "limit is a number from 1 to 200.")),
    };
    let after: Option<(i64, Id)> = match q.after.as_deref() {
        None => None,
        Some(a) => Some(
            a.split_once('.')
                .and_then(|(t, i)| Some((t.parse().ok()?, i.parse().ok()?)))
                .ok_or_else(|| ApiError::bad_request("after", "after is the next value of the page before."))?,
        ),
    };
    let s = seen(app, auth.user_id).await?;
    let f = if kind == "goal" { Some(crate::forecast::current(app, &s.world).await?) } else { None };
    let cals = crate::forecast::calendars(&app.db, &s.world).await?;
    let mut ids: Vec<Id> = s
        .visible
        .iter()
        .copied()
        .filter(|id| {
            let n = &s.world.nodes[id];
            n.kind == kind && (archived || n.archived_at.is_none())
        })
        .collect();
    // Oldest first (IDs are random, so they don't order anything).
    ids.sort_by_key(|id| (s.world.nodes[id].created_at, *id));
    ids.retain(|id| after.is_none_or(|a| (s.world.nodes[id].created_at, *id) > a));
    let next = (ids.len() > limit).then(|| cursor(&s.world.nodes[&ids[limit - 1]]));
    ids.truncate(limit);
    let items: Vec<Value> = ids
        .iter()
        .map(|id| {
            let mut v = item(&s, auth.user_id, *id);
            if let Some(f) = &f {
                v["forecast"] = forecast_of(&s, f, &cals, *id);
            }
            v
        })
        .collect();
    Ok(json!({ if kind == "goal" { "goals" } else { "tasks" }: items, "next": next }))
}

async fn list_goals(State(app): State<Shared>, auth: TokenAuth, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    auth.require("goals:read")?;
    Ok(Json(list_items(&app, &auth, "goal", q).await?))
}

async fn list_tasks(State(app): State<Shared>, auth: TokenAuth, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    auth.require("goals:read")?;
    Ok(Json(list_items(&app, &auth, "task", q).await?))
}

async fn get_goal(State(app): State<Shared>, auth: TokenAuth, Path(id): Path<Id>) -> ApiResult<Json<Value>> {
    auth.require("goals:read")?;
    Ok(Json(full_item(&app, &auth, id, "goal").await?))
}

async fn get_task(State(app): State<Shared>, auth: TokenAuth, Path(id): Path<Id>) -> ApiResult<Json<Value>> {
    auth.require("goals:read")?;
    Ok(Json(full_item(&app, &auth, id, "task").await?))
}

/// An item the person can read, or 404.
async fn readable(app: &Shared, auth: &TokenAuth, id: Id) -> ApiResult<Seen> {
    let s = seen(app, auth.user_id).await?;
    if !s.visible.contains(&id) {
        return Err(no_item());
    }
    Ok(s)
}

async fn list_risks(State(app): State<Shared>, auth: TokenAuth, Path(id): Path<Id>) -> ApiResult<Json<Value>> {
    auth.require("goals:read")?;
    readable(&app, &auth, id).await?;
    Ok(Json(json!({ "risks": risks_json(&app, id).await? })))
}

async fn history(State(app): State<Shared>, auth: TokenAuth, Path(id): Path<Id>) -> ApiResult<Json<Value>> {
    auth.require("goals:read")?;
    let s = readable(&app, &auth, id).await?;
    let foreign = !s.world.owns_space(s.world.nodes[&id].space);
    let events: Vec<Value> = crate::updates::of_node(&app.db, id)
        .await?
        .into_iter()
        .map(|e| {
            json!({
                "at": e.at,
                "by": if foreign { None } else { e.actor.and_then(|u| s.names.get(&u).cloned()) },
                "kind": e.kind,
                "detail": if foreign { Value::Null } else { e.detail.clone() },
            })
        })
        .collect();
    Ok(Json(json!({ "history": events })))
}

// ---------------------------------------------------------------- writing goals and tasks

async fn create_goal(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    JsonBody(b): JsonBody,
) -> ApiResult<Response> {
    auth.require("goals:write")?;
    expect(&b, &[("title", Kind::Text), ("why", Kind::Text), ("team", Kind::IdOrNull), ("parent", Kind::IdOrNull)])?;
    let space = match b.get("team") {
        None | Some(Value::Null) => "personal".to_string(),
        Some(_) => id(&b, "team")?.to_string(),
    };
    let fields = [
        ("title", text(&b, "title").unwrap_or_default()),
        ("why", text(&b, "why").unwrap_or_default()),
        ("parent", text(&b, "parent").unwrap_or_default()),
        ("space", space),
    ];
    let p = post_form(&app, &auth, &h, "/goals", &fields).await?;
    let new = id_in(&p.location, "/goals/").ok_or_else(|| ApiError::internal("no new goal"))?;
    Ok(created(format!("/api/v1/goals/{new}"), full_item(&app, &auth, new, "goal").await?))
}

/// The goal's current statement, for a change that gives only one of title and why.
async fn current(app: &Shared, auth: &TokenAuth, id: Id, kind: &str) -> ApiResult<store::Node> {
    let s = readable(app, auth, id).await?;
    let n = s.world.nodes[&id].clone();
    if n.kind != kind {
        return Err(no_item());
    }
    Ok(n)
}

/// Changes a goal: `title` and `why`; `coverage` and `private`; `achieved`; `rough_size_days`
/// (`[min, max]`). Each group is its own change, applied in that order.
async fn edit_goal(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(gid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("goals:write")?;
    expect(
        &b,
        &[
            ("title", Kind::Text),
            ("why", Kind::Text),
            ("coverage", Kind::Text),
            ("private", Kind::Bool),
            ("achieved", Kind::Bool),
            ("rough_size_days", Kind::RangeOrNull),
        ],
    )?;
    let n = current(&app, &auth, gid, "goal").await?;
    if b.get("title").is_some() || b.get("why").is_some() {
        let fields = [
            ("title", text(&b, "title").unwrap_or(n.title.clone())),
            ("why", text(&b, "why").unwrap_or(n.why.clone())),
        ];
        post_form(&app, &auth, &h, &format!("/goals/{gid}/statement"), &fields).await?;
    }
    let private = flag(&b, "private")?;
    if b.get("coverage").is_some() || private.is_some() {
        let mut fields = vec![("coverage", text(&b, "coverage").or(n.coverage.clone()).unwrap_or_default())];
        if private.unwrap_or(n.private) {
            fields.push(("private", "1".into()));
        }
        post_form(&app, &auth, &h, &format!("/goals/{gid}/shape"), &fields).await?;
    }
    if let Some(a) = flag(&b, "achieved")? {
        let fields = [("achieved", if a { "1" } else { "0" }.to_string())];
        post_form(&app, &auth, &h, &format!("/goals/{gid}/achieved"), &fields).await?;
    }
    if let Some(r) = b.get("rough_size_days") {
        let (min, max) = match r.as_array().map(Vec::as_slice) {
            Some([a, z]) => (a.to_string(), z.to_string()),
            _ => (String::new(), String::new()),
        };
        post_form(&app, &auth, &h, &format!("/goals/{gid}/size"), &[("min", min), ("max", max)]).await?;
    }
    Ok(Json(full_item(&app, &auth, gid, "goal").await?))
}

async fn children(app: &Shared, goal: Id) -> ApiResult<HashSet<Id>> {
    Ok(sqlx::query_scalar("SELECT child_id FROM node_parents WHERE parent_id = ?")
        .bind(goal)
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .collect())
}

/// Adds a step beneath a goal: `{"kind": "task", "title", "estimate_days", "clarity", "needs"}` or
/// `{"kind": "goal", "title", "why", "coverage", "needs", "rough_size_days": [min, max]}`.
async fn add_step(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(gid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Response> {
    auth.require("goals:write")?;
    expect(
        &b,
        &[
            ("kind", Kind::Text),
            ("title", Kind::Text),
            ("why", Kind::Text),
            ("estimate_days", Kind::Number),
            ("clarity", Kind::Text),
            ("coverage", Kind::Text),
            ("needs", Kind::IdOrNull),
            ("rough_size_days", Kind::Range),
        ],
    )?;
    let before = children(&app, gid).await?;
    let size = b.get("rough_size_days").and_then(Value::as_array).cloned().unwrap_or_default();
    let fields = [
        ("kind", text(&b, "kind").unwrap_or_else(|| "task".into())),
        ("title", text(&b, "title").unwrap_or_default()),
        ("estimate", text(&b, "estimate_days").unwrap_or_default()),
        ("clarity", text(&b, "clarity").unwrap_or_else(|| "medium".into())),
        ("coverage", text(&b, "coverage").unwrap_or_else(|| "low".into())),
        ("needs", text(&b, "needs").unwrap_or_default()),
        ("why", text(&b, "why").unwrap_or_default()),
        ("size_min", size.first().map(Value::to_string).unwrap_or_default()),
        ("size_max", size.get(1).map(Value::to_string).unwrap_or_default()),
    ];
    post_form(&app, &auth, &h, &format!("/goals/{gid}/steps"), &fields).await?;
    let new = children(&app, gid).await?.difference(&before).copied().next();
    let new = new.ok_or_else(|| ApiError::internal("no new step"))?;
    let kind = if text(&b, "kind").as_deref() == Some("goal") { "goal" } else { "task" };
    Ok(created(format!("/api/v1/{kind}s/{new}"), full_item(&app, &auth, new, kind).await?))
}

/// Changes a task: any of `title`, `what`, `why`, `estimate_days`, `clarity`, `status` (todo,
/// doing, done) and `remaining_days`; the rest stay as they are.
async fn edit_task(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(tid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("goals:write")?;
    expect(
        &b,
        &[
            ("title", Kind::Text),
            ("what", Kind::Text),
            ("why", Kind::Text),
            ("estimate_days", Kind::Number),
            ("clarity", Kind::Text),
            ("status", Kind::Text),
            ("remaining_days", Kind::Number),
        ],
    )?;
    let n = current(&app, &auth, tid, "task").await?;
    let num = |x: Option<f64>| x.map(|d| d.to_string()).unwrap_or_default();
    let fields = [
        ("title", text(&b, "title").unwrap_or(n.title.clone())),
        ("what", text(&b, "what").unwrap_or(n.what.clone())),
        ("why", text(&b, "why").unwrap_or(n.why.clone())),
        ("estimate", text(&b, "estimate_days").unwrap_or(num(n.estimate_days))),
        ("clarity", text(&b, "clarity").or(n.clarity.clone()).unwrap_or_else(|| "medium".into())),
        ("status", text(&b, "status").unwrap_or(n.status.clone())),
        ("remaining", text(&b, "remaining_days").unwrap_or(num(n.remaining_days))),
    ];
    post_form(&app, &auth, &h, &format!("/tasks/{tid}"), &fields).await?;
    Ok(Json(full_item(&app, &auth, tid, "task").await?))
}

async fn start_task(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(tid): Path<Id>,
) -> ApiResult<Json<Value>> {
    auth.require("goals:write")?;
    post_form(&app, &auth, &h, &format!("/tasks/{tid}/start"), &[]).await?;
    Ok(Json(full_item(&app, &auth, tid, "task").await?))
}

async fn kind_of(app: &Shared, id: Id) -> ApiResult<String> {
    let k: Option<String> =
        sqlx::query_scalar("SELECT kind FROM nodes WHERE id = ?").bind(id).fetch_optional(&app.db).await?;
    k.ok_or_else(no_item)
}

async fn item_after(app: &Shared, auth: &TokenAuth, id: Id) -> ApiResult<Json<Value>> {
    let kind = kind_of(app, id).await?;
    Ok(Json(full_item(app, auth, id, &kind).await?))
}

async fn link(
    app: &Shared,
    auth: &TokenAuth,
    h: &HeaderMap,
    id: Id,
    path: &str,
    fields: &[(&str, String)],
) -> ApiResult<Json<Value>> {
    auth.require("goals:write")?;
    post_form(app, auth, h, &format!("/nodes/{id}/{path}"), fields).await?;
    item_after(app, auth, id).await
}

async fn feed(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path((id, goal)): Path<(Id, Id)>,
) -> ApiResult<Json<Value>> {
    let feeds_bad =
        || ApiError::bad_request("goal", "It can only feed another goal in the same space that you work on.");
    let v = match link(&app, &auth, &h, id, "parents", &[("action", "add".into()), ("goal", goal.to_string())]).await {
        // The website refuses a target its form would never offer as a forged form (403).
        Err(e) if e.status == StatusCode::FORBIDDEN => return Err(feeds_bad()),
        r => r?,
    };
    // The website offers only goals it can link to, and skips any other quietly; say why here.
    if !v["feeds"].as_array().is_some_and(|f| f.contains(&json!(goal))) {
        return Err(feeds_bad());
    }
    Ok(v)
}

async fn unfeed(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path((id, goal)): Path<(Id, Id)>,
) -> ApiResult<Json<Value>> {
    link(&app, &auth, &h, id, "parents", &[("action", "remove".into()), ("goal", goal.to_string())]).await
}

async fn make_home(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path((id, goal)): Path<(Id, Id)>,
) -> ApiResult<Json<Value>> {
    link(&app, &auth, &h, id, "parents", &[("action", "home".into()), ("goal", goal.to_string())]).await
}

async fn need(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path((id, other)): Path<(Id, Id)>,
) -> ApiResult<Json<Value>> {
    let v = link(&app, &auth, &h, id, "needs", &[("action", "add".into()), ("other", other.to_string())]).await?;
    // The website offers only steps it can need, and skips any other quietly; say why here.
    if !v["needs"].as_array().is_some_and(|n| n.contains(&json!(other))) {
        return Err(ApiError::bad_request(
            "other",
            "It can only need another goal or task in the same space that you can see.",
        ));
    }
    Ok(v)
}

async fn unneed(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path((id, other)): Path<(Id, Id)>,
) -> ApiResult<Json<Value>> {
    link(&app, &auth, &h, id, "needs", &[("action", "remove".into()), ("other", other.to_string())]).await
}

async fn archive(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(id): Path<Id>,
) -> ApiResult<Json<Value>> {
    link(&app, &auth, &h, id, "archive", &[]).await
}

async fn restore(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(id): Path<Id>,
) -> ApiResult<Json<Value>> {
    link(&app, &auth, &h, id, "restore", &[]).await
}

/// Claims a team's goal or task without an owner (T13).
async fn claim(State(app): State<Shared>, auth: TokenAuth, h: HeaderMap, Path(id): Path<Id>) -> ApiResult<Json<Value>> {
    auth.require("goals:write")?;
    let team: Option<Option<Id>> =
        sqlx::query_scalar("SELECT team_id FROM nodes WHERE id = ?").bind(id).fetch_optional(&app.db).await?;
    let team = team.flatten().ok_or_else(no_item)?;
    post_form(&app, &auth, &h, &format!("/teams/{team}"), &[("action", "claim".into()), ("node", id.to_string())])
        .await?;
    item_after(&app, &auth, id).await
}

async fn risk_ids(app: &Shared, node: Id) -> ApiResult<HashSet<Id>> {
    Ok(sqlx::query_scalar("SELECT id FROM risks WHERE node_id = ?")
        .bind(node)
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .collect())
}

/// `{"title", "likelihood_pct", "impact_days": [min, max]}`.
async fn add_risk(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(id): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Response> {
    auth.require("goals:write")?;
    expect(&b, &[("title", Kind::Text), ("likelihood_pct", Kind::Number), ("impact_days", Kind::Range)])?;
    let before = risk_ids(&app, id).await?;
    let impact = b.get("impact_days").and_then(Value::as_array).cloned().unwrap_or_default();
    let fields = [
        ("title", text(&b, "title").unwrap_or_default()),
        ("likelihood", text(&b, "likelihood_pct").unwrap_or_default()),
        ("min", impact.first().map(Value::to_string).unwrap_or_default()),
        ("max", impact.get(1).map(Value::to_string).unwrap_or_default()),
    ];
    post_form(&app, &auth, &h, &format!("/nodes/{id}/risks"), &fields).await?;
    let new = risk_ids(&app, id)
        .await?
        .difference(&before)
        .copied()
        .next()
        .ok_or_else(|| ApiError::internal("no new risk"))?;
    let risk = risks_json(&app, id).await?.into_iter().find(|r| r["id"] == json!(new)).unwrap_or(Value::Null);
    Ok(created(format!("/api/v1/risks/{new}"), risk))
}

async fn risk_node(app: &Shared, rid: Id) -> ApiResult<Id> {
    let n: Option<Id> =
        sqlx::query_scalar("SELECT node_id FROM risks WHERE id = ?").bind(rid).fetch_optional(&app.db).await?;
    n.ok_or_else(|| ApiError::not_found("No such risk, or you can't see it."))
}

async fn edit_risk(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(rid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("goals:write")?;
    expect(&b, &[("likelihood_pct", Kind::Number)])?;
    let node = risk_node(&app, rid).await?;
    let fields = [("action", "likelihood".into()), ("likelihood", text(&b, "likelihood_pct").unwrap_or_default())];
    post_form(&app, &auth, &h, &format!("/risks/{rid}"), &fields).await?;
    Ok(Json(risks_json(&app, node).await?.into_iter().find(|r| r["id"] == json!(rid)).unwrap_or(Value::Null)))
}

async fn remove_risk(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(rid): Path<Id>,
) -> ApiResult<Json<Value>> {
    auth.require("goals:write")?;
    risk_node(&app, rid).await?;
    post_form(&app, &auth, &h, &format!("/risks/{rid}"), &[("action", "remove".into()), ("likelihood", String::new())])
        .await?;
    Ok(ok())
}

// ---------------------------------------------------------------- people, offers and shares

async fn people_json(app: &Shared, auth: &TokenAuth, id: Id) -> ApiResult<Value> {
    let s = readable(app, auth, id).await?;
    let v = crate::people::view(&app.db, &s.world, auth.user_id, id, s.world.access(auth.user_id, id)).await?;
    let rows: Vec<Value> = v
        .rows
        .iter()
        .map(|r| json!({ "user": r.user, "username": r.username, "role": r.role.to_lowercase(), "from": if r.from.is_empty() { None } else { Some(&r.from) }, "pending": r.pending }))
        .collect();
    let shares: Vec<Value> = crate::teams::shares_of(&app.db, id)
        .await?
        .into_iter()
        .map(|(sid, team)| json!({ "id": sid, "team": team }))
        .collect();
    Ok(json!({ "people": rows, "shares": if v.foreign { vec![] } else { shares } }))
}

async fn list_people(State(app): State<Shared>, auth: TokenAuth, Path(id): Path<Id>) -> ApiResult<Json<Value>> {
    auth.require("sharing:read")?;
    Ok(Json(people_json(&app, &auth, id).await?))
}

async fn people_post(
    app: &Shared,
    auth: &TokenAuth,
    h: &HeaderMap,
    id: Id,
    fields: &[(&str, String)],
) -> ApiResult<Json<Value>> {
    auth.require("sharing:write")?;
    post_form(app, auth, h, &format!("/nodes/{id}/people"), fields).await?;
    Ok(Json(people_json(app, auth, id).await?))
}

/// `{"user": 42, "role": "contributor" | "watcher"}`: offers a member of the item's team a role.
async fn invite_person(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(id): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("sharing:write")?;
    expect(&b, &[("user", Kind::Id), ("role", Kind::Text)])?;
    let fields =
        [("action", "invite".into()), ("user", id_of(&b, "user")?), ("role", text(&b, "role").unwrap_or_default())];
    people_post(&app, &auth, &h, id, &fields).await
}

fn id_of(b: &Value, k: &str) -> ApiResult<String> {
    id(b, k).map(|i| i.to_string())
}

async fn change_role(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path((id, user)): Path<(Id, Id)>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("sharing:write")?;
    expect(&b, &[("role", Kind::Text)])?;
    let fields =
        [("action", "role".into()), ("user", user.to_string()), ("role", text(&b, "role").unwrap_or_default())];
    people_post(&app, &auth, &h, id, &fields).await
}

async fn remove_person(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path((id, user)): Path<(Id, Id)>,
) -> ApiResult<Json<Value>> {
    let fields = [("action", "remove".into()), ("user", user.to_string()), ("role", String::new())];
    people_post(&app, &auth, &h, id, &fields).await
}

async fn watch(State(app): State<Shared>, auth: TokenAuth, h: HeaderMap, Path(id): Path<Id>) -> ApiResult<Json<Value>> {
    let fields = [("action", "watch".into()), ("user", auth.user_id.to_string()), ("role", String::new())];
    people_post(&app, &auth, &h, id, &fields).await
}

async fn leave_item(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(id): Path<Id>,
) -> ApiResult<Json<Value>> {
    let fields = [("action", "leave".into()), ("user", auth.user_id.to_string()), ("role", String::new())];
    people_post(&app, &auth, &h, id, &fields).await
}

/// `{"user": 42, "note": "…"}`: offers ownership to a member of the item's team.
async fn offer_ownership(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(id): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("sharing:write")?;
    expect(&b, &[("user", Kind::Id), ("note", Kind::Text)])?;
    let fields =
        [("action", "request".into()), ("user", id_of(&b, "user")?), ("note", text(&b, "note").unwrap_or_default())];
    post_form(&app, &auth, &h, &format!("/nodes/{id}/transfer"), &fields).await?;
    Ok(ok())
}

async fn cancel_ownership(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(id): Path<Id>,
) -> ApiResult<Json<Value>> {
    auth.require("sharing:write")?;
    let fields = [("action", "cancel".into()), ("user", "0".into()), ("note", String::new())];
    post_form(&app, &auth, &h, &format!("/nodes/{id}/transfer"), &fields).await?;
    Ok(ok())
}

/// What waits on the person (Focus's "Waiting on you"), by kind.
async fn waiting(app: &Shared, auth: &TokenAuth) -> ApiResult<Vec<Value>> {
    let world = World::load(&app.db, auth.user_id).await?;
    let mut all = crate::people::waiting(&app.db, &world, auth.user_id).await?;
    all.extend(crate::teams::waiting(&app.db, auth.user_id).await?);
    Ok(all
        .into_iter()
        .map(|w| {
            let path = w.href.split('#').next().unwrap_or_default().to_string();
            let (kind, id) = [
                ("invitation", "/invitations/"),
                ("transfer", "/transfers/"),
                ("manager_offer", "/teams/manager/"),
                ("team_move", "/teams/"),
            ]
            .iter()
            .find_map(|(k, p)| path.strip_prefix(p).and_then(|i| i.parse::<Id>().ok()).map(|i| (*k, i)))
            .unwrap_or(("other", 0));
            json!({ "kind": kind, "id": id, "from": w.who, "text": w.text, "subject": w.subject })
        })
        .collect())
}

async fn waiting_of(app: &Shared, auth: &TokenAuth, kind: &str) -> ApiResult<Json<Value>> {
    let items: Vec<Value> = waiting(app, auth).await?.into_iter().filter(|w| w["kind"] == kind).collect();
    Ok(Json(json!({ "waiting": items })))
}

async fn list_invitations(State(app): State<Shared>, auth: TokenAuth) -> ApiResult<Json<Value>> {
    auth.require("sharing:read")?;
    waiting_of(&app, &auth, "invitation").await
}

async fn list_transfers(State(app): State<Shared>, auth: TokenAuth) -> ApiResult<Json<Value>> {
    auth.require("sharing:read")?;
    waiting_of(&app, &auth, "transfer").await
}

fn answer_field(b: &Value, allowed: &[&str]) -> ApiResult<String> {
    let a = text(b, "answer").unwrap_or_default();
    if allowed.contains(&a.as_str()) {
        Ok(a)
    } else {
        Err(ApiError::bad_request("answer", format!("answer is one of: {}.", allowed.join(", "))))
    }
}

async fn answer_invitation(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(id): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("sharing:write")?;
    expect(&b, &[("answer", Kind::Text)])?;
    let a = answer_field(&b, &["accept", "decline"])?;
    post_form(&app, &auth, &h, &format!("/invitations/{id}"), &[("answer", a)]).await?;
    Ok(ok())
}

async fn answer_transfer(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(id): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("sharing:write")?;
    expect(&b, &[("answer", Kind::Text)])?;
    let a = answer_field(&b, &["accept", "decline"])?;
    post_form(&app, &auth, &h, &format!("/transfers/{id}"), &[("answer", a)]).await?;
    Ok(ok())
}

/// `{"team": 7}`: shares a goal with a team in its organization (T4).
async fn share_goal(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(gid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("sharing:write")?;
    expect(&b, &[("team", Kind::Id)])?;
    post_form(&app, &auth, &h, &format!("/nodes/{gid}/share"), &[("to", id_of(&b, "team")?)]).await?;
    Ok(Json(people_json(&app, &auth, gid).await?))
}

async fn stop_share(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(sid): Path<Id>,
) -> ApiResult<Json<Value>> {
    auth.require("sharing:write")?;
    post_form(&app, &auth, &h, &format!("/teams/shares/{sid}"), &[("answer", "stop".into())]).await?;
    Ok(ok())
}

/// `{"team": 7}`: moves a Personal goal, whole, into one of the person's teams (T27).
async fn move_goal(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(gid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("sharing:write")?;
    expect(&b, &[("team", Kind::Id)])?;
    post_form(&app, &auth, &h, &format!("/goals/{gid}/move"), &[("team", id_of(&b, "team")?)]).await?;
    Ok(Json(full_item(&app, &auth, gid, "goal").await?))
}

// ---------------------------------------------------------------- teams

async fn list_teams(State(app): State<Shared>, auth: TokenAuth) -> ApiResult<Json<Value>> {
    auth.require("teams:read")?;
    let db = &app.db;
    let mine = crate::teams::mine(db, auth.user_id).await?;
    let f = crate::teams::forest(db, &mine).await?;
    let managed = crate::teams::managed_by(db, auth.user_id).await?;
    let outline = f.outline_for(&mine, &managed);
    let shown: HashSet<Id> = outline.iter().map(|(id, _)| *id).collect();
    let teams: Vec<Value> = outline
        .into_iter()
        .map(|(id, depth)| {
            let t = &f.teams[&id];
            json!({
                "id": id,
                "name": t.name,
                "parent": t.parent.filter(|p| shown.contains(p)),
                "depth": depth,
                "member": mine.contains(&id),
                "manager": managed.contains(&id),
            })
        })
        .collect();
    Ok(Json(json!({ "teams": teams })))
}

fn policy_json(p: &fluxo_core::teams::Policy) -> Value {
    use fluxo_core::teams::Relation;
    let rows: serde_json::Map<String, Value> = Relation::ALL
        .iter()
        .map(|r| {
            let on = |bits: i64| bits & r.bit() != 0;
            (
                r.key().to_string(),
                json!({ "inherit": on(p.inherit_rows), "shares_in": on(p.share_in), "receives": on(p.share_out), "sees_name": on(p.name_visible) }),
            )
        })
        .collect();
    json!({
        "rows": rows,
        "limits": { "shares_in": p.ceil_share_in, "shares_out": p.ceil_share_out, "names": p.ceil_names },
    })
}

async fn get_team(State(app): State<Shared>, auth: TokenAuth, Path(tid): Path<Id>) -> ApiResult<Json<Value>> {
    auth.require("teams:read")?;
    let db = &app.db;
    let member = crate::teams::is_member(db, tid, auth.user_id).await?;
    let managed = crate::teams::managed_by(db, auth.user_id).await?;
    if !member && !managed.contains(&tid) {
        return Err(ApiError::not_found("No such team, or you can't see it."));
    }
    let f = crate::teams::forest(db, &HashSet::from([tid])).await?;
    let t = f.teams.get(&tid).ok_or_else(|| ApiError::not_found("No such team."))?;
    let managers = crate::teams::managers_of(db, tid).await?;
    let members: Vec<Value> = crate::teams::members(db, tid)
        .await?
        .into_iter()
        .map(|(u, name)| json!({ "id": u, "username": name, "manager": managers.contains(&u) }))
        .collect();
    Ok(Json(json!({
        "id": tid,
        "name": t.name,
        "parent": t.parent,
        "member": member,
        "manager": managed.contains(&tid),
        "members": members,
        "policy": f.effective(tid).map(policy_json),
    })))
}

async fn create_team(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    JsonBody(b): JsonBody,
) -> ApiResult<Response> {
    auth.require("teams:write")?;
    expect(&b, &[("name", Kind::Text), ("parent", Kind::IdOrNull)])?;
    let fields = [("name", text(&b, "name").unwrap_or_default()), ("parent", text(&b, "parent").unwrap_or_default())];
    let p = post_form(&app, &auth, &h, "/teams", &fields).await?;
    let tid = id_in(&p.location, "/teams/").ok_or_else(|| ApiError::internal("no new team"))?;
    let Json(v) = get_team(State(app.clone()), auth, Path(tid)).await?;
    Ok(created(format!("/api/v1/teams/{tid}"), v))
}

async fn team_act(
    app: &Shared,
    auth: &TokenAuth,
    h: &HeaderMap,
    tid: Id,
    fields: Vec<(&str, String)>,
) -> ApiResult<Posted> {
    auth.require("teams:write")?;
    post_form(app, auth, h, &format!("/teams/{tid}"), &fields).await
}

async fn rename_team(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(tid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("teams:write")?;
    expect(&b, &[("name", Kind::Text)])?;
    team_act(&app, &auth, &h, tid, vec![("action", "rename".into()), ("name", text(&b, "name").unwrap_or_default())])
        .await?;
    get_team(State(app), auth, Path(tid)).await
}

/// `{"note": "…"}`: a single-use invitation link (T15). The link is in the answer, this once.
async fn make_link(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(tid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Response> {
    auth.require("teams:write")?;
    expect(&b, &[("note", Kind::Text)])?;
    let p = team_act(
        &app,
        &auth,
        &h,
        tid,
        vec![("action", "invite".into()), ("note", text(&b, "note").unwrap_or_default())],
    )
    .await?;
    let (_, link) = app
        .flash
        .take(&p.session.reference())
        .team_invite
        .filter(|(t, _)| *t == tid)
        .ok_or_else(|| ApiError::internal("no link"))?;
    let invite: Option<Id> = sqlx::query_scalar(
        "SELECT id FROM team_invites WHERE team_id = ? AND created_by = ? ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(tid)
    .bind(auth.user_id)
    .fetch_optional(&app.db)
    .await?;
    Ok(created(format!("/api/v1/teams/{tid}"), json!({ "id": invite, "link": link })))
}

async fn revoke_link(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path((tid, invite)): Path<(Id, Id)>,
) -> ApiResult<Json<Value>> {
    team_act(&app, &auth, &h, tid, vec![("action", "revoke".into()), ("invite", invite.to_string())]).await?;
    Ok(ok())
}

async fn remove_member(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path((tid, user)): Path<(Id, Id)>,
) -> ApiResult<Json<Value>> {
    team_act(&app, &auth, &h, tid, vec![("action", "remove".into()), ("user", user.to_string())]).await?;
    Ok(ok())
}

/// `{"confirm": "<the team's name>"}` when the person is its last member (the team then ends).
async fn leave_team(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(tid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("teams:write")?;
    expect(&b, &[("confirm", Kind::Text)])?;
    team_act(
        &app,
        &auth,
        &h,
        tid,
        vec![("action", "leave".into()), ("confirm", text(&b, "confirm").unwrap_or_default())],
    )
    .await?;
    Ok(ok())
}

async fn offer_manager(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(tid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("teams:write")?;
    expect(&b, &[("user", Kind::Id)])?;
    team_act(&app, &auth, &h, tid, vec![("action", "offer_manager".into()), ("user", id_of(&b, "user")?)]).await?;
    Ok(ok())
}

async fn cancel_manager_offer(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path((tid, user)): Path<(Id, Id)>,
) -> ApiResult<Json<Value>> {
    team_act(&app, &auth, &h, tid, vec![("action", "cancel_offer".into()), ("user", user.to_string())]).await?;
    Ok(ok())
}

async fn step_down(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(tid): Path<Id>,
) -> ApiResult<Json<Value>> {
    team_act(&app, &auth, &h, tid, vec![("action", "step_down".into())]).await?;
    Ok(ok())
}

async fn claim_manager(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(tid): Path<Id>,
) -> ApiResult<Json<Value>> {
    team_act(&app, &auth, &h, tid, vec![("action", "claim_manager".into())]).await?;
    Ok(ok())
}

/// `{"moving": <team, or omitted for this one>, "target": <new parent team, or null for none>}`:
/// proposes moving a team in the organization (managers only, P3).
async fn propose_move(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(tid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("teams:write")?;
    expect(&b, &[("moving", Kind::Id), ("target", Kind::IdOrNull)])?;
    let moving = text(&b, "moving").unwrap_or_else(|| "0".into());
    let target = text(&b, "target").unwrap_or_else(|| "none".into());
    team_act(&app, &auth, &h, tid, vec![("action", "propose".into()), ("moving", moving), ("target", target)]).await?;
    Ok(ok())
}

/// `{"answer": "approve" | "decline" | "cancel", "team": <the team answering for>}`.
async fn answer_move(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(mid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("teams:write")?;
    expect(&b, &[("answer", Kind::Text), ("team", Kind::Id)])?;
    let a = answer_field(&b, &["approve", "decline", "cancel"])?;
    let from = text(&b, "team").unwrap_or_else(|| "0".into());
    post_form(&app, &auth, &h, &format!("/teams/moves/{mid}"), &[("answer", a), ("from", from)]).await?;
    Ok(ok())
}

async fn answer_manager_offer(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(oid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("teams:write")?;
    expect(&b, &[("answer", Kind::Text)])?;
    let a = answer_field(&b, &["accept", "decline"])?;
    post_form(&app, &auth, &h, &format!("/teams/manager/{oid}"), &[("answer", a)]).await?;
    Ok(ok())
}

/// Joins (or declines) a team through an invitation link's token (the last part of the link).
async fn answer_link(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(token): Path<String>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("teams:write")?;
    expect(&b, &[("answer", Kind::Text)])?;
    if token.is_empty()
        || token.len() > 64
        || !token.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err(ApiError::not_found("No such invitation link."));
    }
    let a = answer_field(&b, &["accept", "decline"])?;
    let p = post_form(&app, &auth, &h, &format!("/teams/join/{token}"), &[("answer", a)]).await?;
    Ok(Json(json!({ "ok": true, "team": id_in(&p.location, "/teams/") })))
}

/// The policy as `get_team` shows it. Rows left out keep their current values.
async fn set_policy(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    Path(tid): Path<Id>,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    use fluxo_core::teams::Relation;
    auth.require("teams:write")?;
    expect(&b, &[("rows", Kind::Object), ("limits", Kind::Object)])?;
    if let Some(rows) = b.get("rows").and_then(Value::as_object) {
        let relations: Vec<&str> = Relation::ALL.iter().map(|r| r.key()).collect();
        for (k, row) in rows {
            if !relations.contains(&k.as_str()) {
                return Err(ApiError::bad_request(
                    format!("rows.{k}"),
                    format!("There’s no row {k}. The rows are: {}.", relations.join(", ")),
                ));
            }
            expect_flags(row, &format!("rows.{k}"), &["inherit", "shares_in", "receives", "sees_name"])?;
        }
    }
    if let Some(l) = b.get("limits") {
        expect_flags(l, "limits", &["shares_in", "shares_out", "names"])?;
    }
    let f = crate::teams::forest(&app.db, &HashSet::from([tid])).await?;
    let Some(t) = f.teams.get(&tid) else { return Err(ApiError::not_found("No such team, or you can't see it.")) };
    let now_p = f.effective(tid).cloned().unwrap_or_default();
    let mut fields: Vec<(&str, String)> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    for r in Relation::ALL {
        let row = b.get("rows").and_then(|rows| rows.get(r.key()));
        let pick =
            |k: &str, bits: i64| row.and_then(|x| x.get(k)).and_then(Value::as_bool).unwrap_or(bits & r.bit() != 0);
        for (prefix, k, bits) in [
            ("inherit", "inherit", now_p.inherit_rows),
            ("in", "shares_in", now_p.share_in),
            ("out", "receives", now_p.share_out),
            ("name", "sees_name", now_p.name_visible),
        ] {
            if pick(k, bits) {
                keys.push(format!("{prefix}_{}", r.key()));
            }
        }
    }
    let limits = b.get("limits");
    for (k, field, cur) in [
        ("shares_in", "ceil_in", now_p.ceil_share_in),
        ("shares_out", "ceil_out", now_p.ceil_share_out),
        ("names", "ceil_names", now_p.ceil_names),
    ] {
        if limits.and_then(|l| l.get(k)).and_then(Value::as_bool).unwrap_or(cur) {
            keys.push(field.to_string());
        }
    }
    if t.parent.is_some() && Relation::ALL.iter().all(|r| keys.contains(&format!("inherit_{}", r.key()))) {
        keys.push("inherit_all".into());
    }
    let owned: Vec<(String, String)> = keys.into_iter().map(|k| (k, "1".to_string())).collect();
    for (k, v) in &owned {
        fields.push((k.as_str(), v.clone()));
    }
    post_form(&app, &auth, &h, &format!("/teams/{tid}/policy"), &fields).await?;
    get_team(State(app), auth, Path(tid)).await
}

// ---------------------------------------------------------------- Focus and Updates

async fn focus(State(app): State<Shared>, auth: TokenAuth) -> ApiResult<Json<Value>> {
    auth.require("focus:read")?;
    let world = World::load(&app.db, auth.user_id).await?;
    let f = crate::forecast::current(&app, &world).await?;
    let cals = crate::forecast::calendars(&app.db, &world).await?;
    let today = cals.get(&auth.user_id).cloned().unwrap_or_default().today(now()).to_string();
    let hidden = crate::ranking::snoozed(&app.db, auth.user_id, &today).await?;
    let items: Vec<Value> = crate::ranking::rank(&app, &app.db, &world, &f, auth.user_id)
        .await?
        .into_iter()
        .filter(|i| !hidden.contains(&i.key))
        .map(|i| {
            json!({
                "key": i.key,
                "kind": i.kind.key(),
                "title": i.title,
                "why": i.why,
                "facts": i.pills,
                "goals": i.goals,
                "saves_days": i.gain,
                "blocked_by": i.blocked_by.map(|b| b.0),
                "can_start": i.startable,
            })
        })
        .collect();
    Ok(Json(json!({ "next_up": items, "waiting": waiting(&app, &auth).await? })))
}

async fn updates(State(app): State<Shared>, auth: TokenAuth) -> ApiResult<Json<Value>> {
    auth.require("focus:read")?;
    let world = World::load(&app.db, auth.user_id).await?;
    let names = store::usernames(&app.db).await?;
    let read = crate::updates::last_read(&app.db, auth.user_id).await?;
    let mut lines: Vec<crate::updates::Line> = crate::updates::for_user(&app.db, &world, auth.user_id)
        .await?
        .iter()
        .map(|e| crate::updates::describe(e, &world, &names, auth.user_id, read))
        .collect();
    lines.extend(
        crate::teams::updates_for(&app.db, auth.user_id)
            .await?
            .iter()
            .map(|e| crate::teams::describe(e, &names, auth.user_id, read)),
    );
    lines.sort_by_key(|l| std::cmp::Reverse(l.at));
    let out: Vec<Value> = lines
        .into_iter()
        .map(|l| {
            json!({
                "at": l.at,
                "text": format!("{}{}{}", l.before, l.subject, l.after),
                "context": l.context,
                "why": l.why,
                "unread": l.unread,
            })
        })
        .collect();
    Ok(Json(json!({ "updates": out, "read_up_to": read })))
}

/// `{"up_to": <time of the newest Update read>}`; without it, everything until now.
async fn mark_read(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("focus:write")?;
    expect(&b, &[("up_to", Kind::Number)])?;
    let upto = text(&b, "up_to").unwrap_or_else(|| now().to_string());
    post_form(&app, &auth, &h, "/updates/read", &[("upto", upto)]).await?;
    Ok(ok())
}

/// `{"key": "task:12"}`: hides a Next up item until tomorrow.
async fn snooze(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("focus:write")?;
    expect(&b, &[("key", Kind::Text)])?;
    post_form(&app, &auth, &h, "/focus/snooze", &[("item", text(&b, "key").unwrap_or_default())]).await?;
    Ok(ok())
}

// ---------------------------------------------------------------- working calendar

async fn calendar(State(app): State<Shared>, auth: TokenAuth) -> ApiResult<Json<Value>> {
    auth.require("calendar:read")?;
    let row: Option<(i64, String, String)> =
        sqlx::query_as("SELECT workdays_mask, time_zone, days_off FROM user_calendar WHERE user_id = ?")
            .bind(auth.user_id)
            .fetch_optional(&app.db)
            .await?;
    let (mask, tz, off) = row.unwrap_or((0b0011111, "UTC".into(), "[]".into()));
    let days: Vec<i64> = (0..7).filter(|d| mask & (1 << d) != 0).collect();
    let off: Vec<String> = serde_json::from_str(&off).unwrap_or_default();
    Ok(Json(json!({ "working_days": days, "time_zone": tz, "days_off": off })))
}

/// `{"working_days": [0, 1, 2, 3, 4], "time_zone": "Europe/Lisbon"}` (0 is Monday).
async fn set_calendar(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    auth.require("calendar:write")?;
    expect(&b, &[("working_days", Kind::Weekdays), ("time_zone", Kind::Text)])?;
    let Json(cur) = calendar(State(app.clone()), auth.clone()).await?;
    let days: Vec<i64> = b
        .get("working_days")
        .or(cur.get("working_days"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    let mut fields: Vec<(&str, String)> = Vec::new();
    let keys = ["d0", "d1", "d2", "d3", "d4", "d5", "d6"];
    for d in days.iter().filter(|d| (0..7).contains(*d)) {
        fields.push((keys[*d as usize], "1".into()));
    }
    fields.push(("time_zone", text(&b, "time_zone").or_else(|| text(&cur, "time_zone")).unwrap_or_default()));
    post_form(&app, &auth, &h, "/settings/calendar", &fields).await?;
    calendar(State(app), auth).await
}

async fn days_off(app: &Shared, auth: &TokenAuth, h: &HeaderMap, b: &Value, action: &str) -> ApiResult<Json<Value>> {
    auth.require("calendar:write")?;
    expect(b, &[("from", Kind::Text), ("to", Kind::Text)])?;
    let from = text(b, "from").unwrap_or_default();
    let to = text(b, "to").unwrap_or_else(|| from.clone());
    post_form(app, auth, h, "/settings/calendar/days-off", &[("action", action.into()), ("from", from), ("to", to)])
        .await?;
    calendar(State(app.clone()), auth.clone()).await
}

/// `{"from": "2026-12-24", "to": "2026-12-31"}` (`to` defaults to `from`).
async fn add_days_off(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    days_off(&app, &auth, &h, &b, "add").await
}

async fn remove_days_off(
    State(app): State<Shared>,
    auth: TokenAuth,
    h: HeaderMap,
    JsonBody(b): JsonBody,
) -> ApiResult<Json<Value>> {
    days_off(&app, &auth, &h, &b, "remove").await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alerts_and_locations() {
        let page = r#"<p class="callout error above" role="alert">Give it a <b>title</b> &amp; a &#39;why&#39;.</p>"#;
        assert_eq!(alert(page).as_deref(), Some("Give it a title & a 'why'."));
        assert_eq!(alert("<p>fine</p>"), None);
        assert_eq!(query_param("/goals/5?error=title#edit", "error").as_deref(), Some("title"));
        assert_eq!(id_in(&Some("/goals/42#path".into()), "/goals/"), Some(42));
        assert_eq!(id_in(&Some("/teams/7?done=made".into()), "/teams/"), Some(7));
    }
}

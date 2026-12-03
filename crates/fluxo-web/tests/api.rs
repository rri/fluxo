//! The API (docs/api.md, API1–API10): tokens, scopes, "Sign in with fluxo", and `/api/v1` doing what
//! the website does, no more.

mod common;
use common::*;

use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::json;
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------- tokens (API1, API2, API8)

#[tokio::test]
async fn api8_personal_tokens_are_made_in_settings_shown_once_and_revoked() {
    let (app, secret) = with_ada(true).await;
    let c = sign_in(&app, "ada", Some(&secret)).await;
    let t = csrf(&send(&app, "GET", "/settings", Some(&c), None).await.body);
    let form = |pw: &str, code: &str| {
        format!("csrf={t}&name=Weekly+report&expires=90&goals%3Aread=1&focus%3Awrite=1&password={pw}&code={code}")
    };
    // The password and a current code are both needed: a token acts without two-factor.
    let r = send(&app, "POST", "/settings/tokens", Some(&c), Some(&form("a+long+enough+password", "000000"))).await;
    assert_eq!(r.location.as_deref(), Some("/settings?error=token-confirm#tok-h"));
    let r =
        send(&app, "POST", "/settings/tokens", Some(&c), Some(&format!("csrf={t}&name=&expires=90&goals%3Aread=1")))
            .await;
    assert_eq!(r.location.as_deref(), Some("/settings?error=token-name#tok-h"));
    // Signing in just used this time step's code, and a code works once: the next one is accepted.
    let code = fluxo_web::auth::totp::code_at(&secret, fluxo_web::now() as u64 + 30);
    let r = send(&app, "POST", "/settings/tokens", Some(&c), Some(&form("a+long+enough+password", &code))).await;
    assert_eq!(r.location.as_deref(), Some("/settings?done=token-made#tok-h"));

    let page = send(&app, "GET", "/settings", Some(&c), None).await.body;
    let at = page.find("value=\"fluxo_pat_").expect("shown once");
    let token = page[at + 7..].split('"').next().unwrap().to_string();
    assert!(page.contains("Weekly report") && page.contains("Expires ") && page.contains("Never used"));
    assert!(page.contains("Goals, tasks and risks") && page.contains("Focus and Updates"));
    assert!(!send(&app, "GET", "/settings", Some(&c), None).await.body.contains(&token), "never again");
    let stored: Vec<u8> = sqlx::query_scalar("SELECT token_hash FROM api_tokens").fetch_one(&app.db).await.unwrap();
    assert_eq!(stored, Sha256::digest(token.as_bytes()).to_vec(), "only the hash is stored");

    // It works within its scopes: goals:read, and focus:write (which includes focus:read).
    assert_eq!(api(&app, "GET", "/api/v1/goals", Some(&token), None).await.status, StatusCode::OK);
    assert_eq!(api(&app, "GET", "/api/v1/updates", Some(&token), None).await.status, StatusCode::OK);
    let r = api(&app, "POST", "/api/v1/goals", Some(&token), Some(json!({ "title": "X" }))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["error"], "insufficient_scope");
    assert!(r.headers["www-authenticate"].to_str().unwrap().contains("scope=\"goals:write\""));

    // Revoked: it stops working at once.
    let id: i64 = sqlx::query_scalar("SELECT id FROM api_tokens").fetch_one(&app.db).await.unwrap();
    let r = send(&app, "POST", "/settings/tokens/revoke", Some(&c), Some(&format!("csrf={t}&id={id}"))).await;
    assert_eq!(r.location.as_deref(), Some("/settings?done=token-revoked#tok-h"));
    let r = api(&app, "GET", "/api/v1/goals", Some(&token), None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.json["error"], "invalid_token");
}

#[tokio::test]
async fn api1_requests_need_a_valid_bearer_token_and_never_a_cookie() {
    let (app, _) = with_ada(false).await;
    let c = sign_in(&app, "ada", None).await;
    let r = api(&app, "GET", "/api/v1/profile", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.json["error"], "unauthorized");
    assert!(r.headers.contains_key("www-authenticate"));
    // A signed-in browser's cookie is no token.
    let r = send(&app, "GET", "/api/v1/profile", Some(&c), None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    for bad in ["nonsense", "fluxo_pat_nope", "fluxo_rt_nope"] {
        assert_eq!(api(&app, "GET", "/api/v1/profile", Some(bad), None).await.status, StatusCode::UNAUTHORIZED);
    }
    let ada = user_id(&app, "ada").await;
    let token = token_for(&app, ada, "profile:read").await;
    let r = api(&app, "GET", "/api/v1/profile", Some(&token), None).await;
    assert_eq!(r.json["username"], "ada");
    assert_eq!(r.headers["cache-control"], "no-store");
    // An expired token, or one whose account owes a new password, doesn't work.
    sqlx::query("UPDATE users SET must_reset_password = 1").execute(&app.db).await.unwrap();
    assert_eq!(api(&app, "GET", "/api/v1/profile", Some(&token), None).await.status, StatusCode::UNAUTHORIZED);
    sqlx::query("UPDATE users SET must_reset_password = 0").execute(&app.db).await.unwrap();
    sqlx::query("UPDATE api_tokens SET expires_at = 1").execute(&app.db).await.unwrap();
    assert_eq!(api(&app, "GET", "/api/v1/profile", Some(&token), None).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn api9_recovery_ends_every_token() {
    let (app, _) = with_ada(false).await;
    let ada = user_id(&app, "ada").await;
    let token = token_for(&app, ada, "profile:read").await;
    let mut conn = app.db.acquire().await.unwrap();
    fluxo_web::api::token::revoke_all(&mut conn, ada).await.unwrap();
    drop(conn);
    assert_eq!(api(&app, "GET", "/api/v1/profile", Some(&token), None).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn api7_tokens_are_rate_limited() {
    let (app, _) = with_ada(false).await;
    let token = token_for(&app, user_id(&app, "ada").await, "profile:read").await;
    for _ in 0..120 {
        assert_eq!(api(&app, "GET", "/api/v1/profile", Some(&token), None).await.status, StatusCode::OK);
    }
    let r = api(&app, "GET", "/api/v1/profile", Some(&token), None).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(r.headers["retry-after"], "60");
}

// ---------------------------------------------------------------- what tokens can't reach (API2, API10)

#[tokio::test]
async fn api10_no_token_reaches_the_account_tokens_or_administrator_tools() {
    let (app, _) = with_ada(false).await;
    let token = token_for(&app, user_id(&app, "ada").await, ALL_SCOPES).await;
    for path in [
        "/settings/password",
        "/settings/2fa/off",
        "/settings/2fa/codes",
        "/settings/sessions/end-others",
        "/settings/tokens",
        "/settings/apps/disconnect",
        "/settings/delete",
        "/settings/admin/signup",
        "/settings/admin/role",
        "/settings/admin/invites",
        "/settings/admin/recovery",
        "/settings/profile",
        "/goals",
        "/logout",
    ] {
        let r = api(&app, "POST", path, Some(&token), Some(json!({}))).await;
        assert!(
            r.status == StatusCode::SEE_OTHER
                || r.status == StatusCode::UNSUPPORTED_MEDIA_TYPE
                || r.status == StatusCode::UNPROCESSABLE_ENTITY,
            "{path}: {}",
            r.status
        );
        assert_ne!(r.headers.get("location").map(|l| l.to_str().unwrap()), Some("/settings?done=password"), "{path}");
    }
    let r = api(&app, "GET", "/settings", Some(&token), None).await;
    assert_eq!(r.headers["location"], "/login", "pages want a signed-in browser");
}

/// Every form the website posts to is either done through the API or kept to the browser on
/// purpose (API3): a new form fails here until it's one or the other.
#[test]
fn api3_every_website_form_is_in_the_api_or_kept_to_the_browser() {
    let lib = include_str!("../src/lib.rs");
    let v1 = include_str!("../src/api/v1.rs");
    let browser_only = [
        // signing in and out, accounts and recovery
        "/setup",
        "/signup",
        "/join/{token}",
        "/login",
        "/login/2fa",
        "/login/recovery",
        "/logout",
        "/locked",
        "/reset-password",
        // the account itself
        "/settings/profile",
        "/settings/password",
        "/settings/theme",
        "/settings/sessions/end",
        "/settings/sessions/end-others",
        "/settings/2fa/setup",
        "/settings/2fa/codes",
        "/settings/2fa/off",
        "/settings/delete",
        "/settings/tokens",
        "/settings/tokens/revoke",
        "/settings/apps/disconnect",
        "/authorize/{request}",
        "/oauth/token",
        "/oauth/revoke",
        // Administrators
        "/settings/admin/signup",
        "/settings/admin/retention",
        "/settings/admin/invites",
        "/settings/admin/invites/revoke",
        "/settings/admin/recovery",
        "/settings/admin/role",
        "/settings/admin/recovery/revoke",
        // previews that change nothing
        "/teams/{id}/policy/preview",
    ];
    // Content forms, each with the API path that runs it.
    let api_forms = [
        ("/updates/read", "/updates/read\""),
        ("/focus/snooze", "/focus/snooze\""),
        ("/tasks/{id}/start", "/tasks/{tid}/start"),
        ("/goals", "\"/goals\", &fields"),
        ("/goals/{id}/steps", "/goals/{gid}/steps"),
        ("/goals/{id}/statement", "/goals/{gid}/statement"),
        ("/goals/{id}/shape", "/goals/{gid}/shape"),
        ("/goals/{id}/achieved", "/goals/{gid}/achieved"),
        ("/goals/{id}/size", "/goals/{gid}/size"),
        ("/tasks/{id}", "/tasks/{tid}\""),
        ("/nodes/{id}/parents", "\"parents\""),
        ("/nodes/{id}/needs", "\"needs\""),
        ("/nodes/{id}/risks", "/nodes/{id}/risks"),
        ("/nodes/{id}/archive", "\"archive\""),
        ("/nodes/{id}/restore", "\"restore\""),
        ("/risks/{id}", "/risks/{rid}"),
        ("/nodes/{id}/people", "/nodes/{id}/people"),
        ("/nodes/{id}/transfer", "/nodes/{id}/transfer"),
        ("/nodes/{id}/share", "/nodes/{gid}/share"),
        ("/goals/{id}/move", "/goals/{gid}/move"),
        ("/teams", "\"/teams\", &fields"),
        ("/teams/{id}", "/teams/{tid}\""),
        ("/teams/manager/{id}", "/teams/manager/{oid}"),
        ("/teams/{id}/policy", "/teams/{tid}/policy"),
        ("/teams/moves/{id}", "/teams/moves/{mid}"),
        ("/teams/shares/{id}", "/teams/shares/{sid}"),
        ("/teams/join/{token}", "/teams/join/{token}"),
        ("/invitations/{id}", "/invitations/{id}"),
        ("/transfers/{id}", "/transfers/{id}"),
        ("/settings/calendar", "/settings/calendar\""),
        ("/settings/calendar/days-off", "/settings/calendar/days-off"),
    ];
    for line in lib.lines().filter(|l| l.trim_start().starts_with(".route(\"") && l.contains("post(")) {
        let path = line.split('"').nth(1).unwrap();
        if path.starts_with("/api/") {
            continue;
        }
        let api = api_forms.iter().find(|(p, _)| *p == path);
        assert!(
            browser_only.contains(&path) || api.is_some(),
            "{path} is a new form: give it an API endpoint (src/api/v1.rs) or list it as browser-only here"
        );
        if let Some((_, used)) = api {
            assert!(v1.contains(used), "{path}: the API doesn't run it ({used})");
        }
    }
}

// ---------------------------------------------------------------- goals and tasks (API3, API4)

#[tokio::test]
async fn api3_goals_and_tasks_are_made_and_changed_as_on_the_website() {
    let (app, _) = with_ada(false).await;
    let ada = user_id(&app, "ada").await;
    let t = token_for(&app, ada, "goals:write").await;
    let r =
        api(&app, "POST", "/api/v1/goals", Some(&t), Some(json!({ "title": "Launch", "why": "Customers wait" }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    let g = r.json["id"].as_i64().unwrap();
    assert_eq!(r.json["space"], json!({ "personal": true }));
    assert_eq!(r.json["access"], "owner");
    assert_eq!(r.json["coverage"], "low");

    // Refused as the website refuses, with its words.
    let r = api(&app, "POST", "/api/v1/goals", Some(&t), Some(json!({ "title": "" }))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.json["message"].as_str().unwrap().contains("title"), "{}", r.json);

    let r = api(
        &app,
        "POST",
        &format!("/api/v1/goals/{g}/steps"),
        Some(&t),
        Some(json!({ "title": "Schema", "estimate_days": 3, "clarity": "high" })),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    let schema = r.json["id"].as_i64().unwrap();
    assert_eq!(r.json["kind"], "task");
    assert_eq!(r.json["estimate_days"], 3.0);
    let r = api(
        &app,
        "POST",
        &format!("/api/v1/goals/{g}/steps"),
        Some(&t),
        Some(json!({ "title": "API", "estimate_days": "5", "needs": schema })),
    )
    .await;
    let api_task = r.json["id"].as_i64().unwrap();
    assert_eq!(r.json["needs"], json!([schema]));
    let r = api(&app, "POST", &format!("/api/v1/goals/{g}/steps"), Some(&t), Some(json!({ "kind": "goal", "title": "Accounts", "why": "Sign in", "coverage": "full", "rough_size_days": [2, 4] }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    assert_eq!(r.json["rough_size_days"], json!([2.0, 4.0]));
    let r = api(
        &app,
        "POST",
        &format!("/api/v1/goals/{g}/steps"),
        Some(&t),
        Some(json!({ "title": "Bad", "estimate_days": "lots" })),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.json["error"], "estimate");

    // Changes keep what they don't mention.
    let r =
        api(&app, "PATCH", &format!("/api/v1/tasks/{api_task}"), Some(&t), Some(json!({ "status": "doing" }))).await;
    assert_eq!(r.json["status"], "doing", "{}", r.json);
    assert_eq!(r.json["title"], "API");
    let r = api(
        &app,
        "PATCH",
        &format!("/api/v1/goals/{g}"),
        Some(&t),
        Some(json!({ "why": "Customers are waiting", "coverage": "full" })),
    )
    .await;
    assert_eq!(
        (r.json["title"].as_str(), r.json["why"].as_str(), r.json["coverage"].as_str()),
        (Some("Launch"), Some("Customers are waiting"), Some("full"))
    );
    assert!(r.json["forecast"]["p85"].is_string(), "{}", r.json);
    assert!(r.json["forecast"]["criticality"].as_object().unwrap().contains_key(&schema.to_string()));

    // Needs, risks, archive and history.
    let r = api(&app, "DELETE", &format!("/api/v1/items/{api_task}/needs/{schema}"), Some(&t), None).await;
    assert_eq!(r.json["needs"], json!([]));
    let r = api(&app, "PUT", &format!("/api/v1/items/{api_task}/needs/{api_task}"), Some(&t), None).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "nothing needs itself");
    let r = api(
        &app,
        "POST",
        &format!("/api/v1/items/{schema}/risks"),
        Some(&t),
        Some(json!({ "title": "Vendor slips", "likelihood_pct": 40, "impact_days": [1, 3] })),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    let risk = r.json["id"].as_i64().unwrap();
    let r = api(&app, "PATCH", &format!("/api/v1/risks/{risk}"), Some(&t), Some(json!({ "likelihood_pct": 70 }))).await;
    assert_eq!(r.json["likelihood_pct"], 70);
    assert_eq!(api(&app, "DELETE", &format!("/api/v1/risks/{risk}"), Some(&t), None).await.status, StatusCode::OK);
    let r = api(&app, "POST", &format!("/api/v1/items/{schema}/archive"), Some(&t), None).await;
    assert!(r.json["archived_at"].is_i64(), "{}", r.json);
    let r = api(&app, "GET", &format!("/api/v1/items/{schema}/history"), Some(&t), None).await;
    let kinds: Vec<&str> = r.json["history"].as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert!(kinds.contains(&"created") && kinds.contains(&"archived"), "{kinds:?}");
    let goals = api(&app, "GET", "/api/v1/goals", Some(&t), None).await.json;
    assert_eq!(goals["goals"].as_array().unwrap().len(), 2);
    assert_eq!(
        api(&app, "GET", "/api/v1/tasks", Some(&t), None).await.json["tasks"].as_array().unwrap().len(),
        1,
        "archived left out"
    );
    assert_eq!(
        api(&app, "GET", "/api/v1/tasks?archived=true", Some(&t), None).await.json["tasks"].as_array().unwrap().len(),
        2
    );
}

#[tokio::test]
async fn api3_a_token_sees_and_does_only_what_its_person_may() {
    let (app, _) = with_ada(false).await;
    let ada = user_id(&app, "ada").await;
    let kofi = add_user(&app, "kofi", false).await;
    let bo = add_user(&app, "bo", false).await;
    let red = team_with(&app, "Red", None, &[ada, kofi]).await;
    let (ta, tk, tb) = (
        token_for(&app, ada, ALL_SCOPES).await,
        token_for(&app, kofi, ALL_SCOPES).await,
        token_for(&app, bo, ALL_SCOPES).await,
    );
    let g =
        api(&app, "POST", "/api/v1/goals", Some(&ta), Some(json!({ "title": "Red plan", "why": "W", "team": red })))
            .await
            .json;
    let g = g["id"].as_i64().unwrap();
    let mine = api(&app, "POST", "/api/v1/goals", Some(&ta), Some(json!({ "title": "Diary", "why": "W" }))).await.json
        ["id"]
        .as_i64()
        .unwrap();
    // A teammate reads the team's goal; nobody reads ada's Personal goal; outsiders read neither.
    let r = api(&app, "GET", &format!("/api/v1/goals/{g}"), Some(&tk), None).await;
    assert_eq!(r.json["access"], "reader");
    assert_eq!(r.json["space"]["name"], "Red");
    for (t, id) in [(&tk, mine), (&tb, g), (&tb, mine)] {
        let r = api(&app, "GET", &format!("/api/v1/goals/{id}"), Some(t), None).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(api(&app, "GET", "/api/v1/goals", Some(&tb), None).await.json["goals"], json!([]));
    // A reader can't change it (the website wouldn't let them either).
    let r = api(&app, "PATCH", &format!("/api/v1/goals/{g}"), Some(&tk), Some(json!({ "title": "Mine now" }))).await;
    assert!(matches!(r.status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND), "{}", r.status);
    let r = api(
        &app,
        "POST",
        &format!("/api/v1/goals/{mine}/steps"),
        Some(&tb),
        Some(json!({ "title": "Sneak", "estimate_days": 1 })),
    )
    .await;
    assert!(matches!(r.status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND), "{}", r.status);
    let n: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM nodes WHERE title = 'Sneak'").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 0);
    // Ada invites kofi to contribute; kofi accepts through the API and can then add a step.
    let r = api(
        &app,
        "POST",
        &format!("/api/v1/items/{g}/people"),
        Some(&ta),
        Some(json!({ "user": kofi, "role": "contributor" })),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let w = api(&app, "GET", "/api/v1/invitations", Some(&tk), None).await.json;
    let inv = w["waiting"][0]["id"].as_i64().expect("an invitation waits");
    assert_eq!(
        api(&app, "POST", &format!("/api/v1/invitations/{inv}"), Some(&tk), Some(json!({ "answer": "accept" })))
            .await
            .status,
        StatusCode::OK
    );
    let r = api(
        &app,
        "POST",
        &format!("/api/v1/goals/{g}/steps"),
        Some(&tk),
        Some(json!({ "title": "Kofi's part", "estimate_days": 2 })),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    let people = api(&app, "GET", &format!("/api/v1/items/{g}/people"), Some(&ta), None).await.json;
    assert!(
        people["people"].as_array().unwrap().iter().any(|p| p["username"] == "kofi" && p["role"] == "contributor"),
        "{people}"
    );
}

// ---------------------------------------------------------------- teams, Focus, calendar

#[tokio::test]
async fn api3_teams_links_joining_and_policies() {
    let (app, _) = with_ada(false).await;
    let ada = user_id(&app, "ada").await;
    let kofi = add_user(&app, "kofi", false).await;
    let (ta, tk) = (token_for(&app, ada, ALL_SCOPES).await, token_for(&app, kofi, ALL_SCOPES).await);
    let r = api(&app, "POST", "/api/v1/teams", Some(&ta), Some(json!({ "name": "Platform" }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    let team = r.json["id"].as_i64().unwrap();
    assert_eq!(r.json["members"][0]["manager"], true);
    let r = api(&app, "POST", "/api/v1/teams", Some(&ta), Some(json!({ "name": "Platform" }))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "names are unique beside each other");
    // A link, shown once, that kofi uses to join.
    let r =
        api(&app, "POST", &format!("/api/v1/teams/{team}/links"), Some(&ta), Some(json!({ "note": "Welcome" }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.json);
    let link = r.json["link"].as_str().unwrap().to_string();
    assert!(link.starts_with("https://fluxo.test/teams/join/"), "{link}");
    let token = link.rsplit('/').next().unwrap();
    assert_eq!(api(&app, "GET", &format!("/api/v1/teams/{team}"), Some(&tk), None).await.status, StatusCode::NOT_FOUND);
    let r =
        api(&app, "POST", &format!("/api/v1/team-links/{token}"), Some(&tk), Some(json!({ "answer": "accept" }))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    let r = api(&app, "GET", &format!("/api/v1/teams/{team}"), Some(&tk), None).await;
    assert_eq!(r.json["members"].as_array().unwrap().len(), 2);
    let r =
        api(&app, "POST", &format!("/api/v1/team-links/{token}"), Some(&tk), Some(json!({ "answer": "accept" }))).await;
    assert!(r.status.is_client_error(), "single use");
    // Policies: as get_team shows them.
    let r = api(
        &app,
        "PUT",
        &format!("/api/v1/teams/{team}/policy"),
        Some(&ta),
        Some(json!({ "rows": { "rest": { "sees_name": false } } })),
    )
    .await;
    assert_eq!(r.json["policy"]["rows"]["rest"]["sees_name"], false, "{}", r.json);
    assert_eq!(r.json["policy"]["rows"]["rest"]["shares_in"], true, "the rest stays");
    let teams = api(&app, "GET", "/api/v1/teams", Some(&tk), None).await.json;
    assert_eq!(teams["teams"][0]["name"], "Platform");
    assert_eq!(api(&app, "POST", &format!("/api/v1/teams/{team}/leave"), Some(&tk), None).await.status, StatusCode::OK);
    assert_eq!(api(&app, "GET", &format!("/api/v1/teams/{team}"), Some(&tk), None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn api3_focus_updates_and_the_working_calendar() {
    let (app, _) = with_ada(false).await;
    let t = token_for(&app, user_id(&app, "ada").await, ALL_SCOPES).await;
    let g = api(&app, "POST", "/api/v1/goals", Some(&t), Some(json!({ "title": "Ship", "why": "W" }))).await.json["id"]
        .as_i64()
        .unwrap();
    api(&app, "PATCH", &format!("/api/v1/goals/{g}"), Some(&t), Some(json!({ "coverage": "full" }))).await;
    let task = api(
        &app,
        "POST",
        &format!("/api/v1/goals/{g}/steps"),
        Some(&t),
        Some(json!({ "title": "Build", "estimate_days": 4 })),
    )
    .await
    .json["id"]
        .as_i64()
        .unwrap();
    let f = api(&app, "GET", "/api/v1/focus", Some(&t), None).await.json;
    let first = &f["next_up"][0];
    assert_eq!((first["title"].as_str(), first["kind"].as_str()), (Some("Build"), Some("do")), "{f}");
    assert_eq!(first["can_start"], task);
    let r = api(&app, "POST", &format!("/api/v1/tasks/{task}/start"), Some(&t), None).await;
    assert_eq!(r.json["status"], "doing");
    let key = format!("task:{task}");
    assert_eq!(
        api(&app, "POST", "/api/v1/focus/snooze", Some(&t), Some(json!({ "key": key }))).await.status,
        StatusCode::OK
    );
    assert!(
        api(&app, "GET", "/api/v1/focus", Some(&t), None).await.json["next_up"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["key"] != key.as_str())
    );
    assert_eq!(api(&app, "GET", "/api/v1/updates", Some(&t), None).await.status, StatusCode::OK);
    assert_eq!(api(&app, "POST", "/api/v1/updates/read", Some(&t), None).await.status, StatusCode::OK);

    let c = api(&app, "GET", "/api/v1/calendar", Some(&t), None).await.json;
    assert_eq!(c["working_days"], json!([0, 1, 2, 3, 4]));
    let r = api(
        &app,
        "PUT",
        "/api/v1/calendar",
        Some(&t),
        Some(json!({ "working_days": [0, 1, 2, 3], "time_zone": "Europe/Lisbon" })),
    )
    .await;
    assert_eq!(
        (r.json["working_days"].clone(), r.json["time_zone"].clone()),
        (json!([0, 1, 2, 3]), json!("Europe/Lisbon")),
        "{}",
        r.json
    );
    let r = api(&app, "PUT", "/api/v1/calendar", Some(&t), Some(json!({ "time_zone": "Mars/Phobos" }))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.json["message"].as_str().unwrap().contains("time zone"), "{}", r.json);
    let r = api(
        &app,
        "POST",
        "/api/v1/calendar/days-off",
        Some(&t),
        Some(json!({ "from": "2026-12-24", "to": "2026-12-26" })),
    )
    .await;
    assert_eq!(r.json["days_off"].as_array().unwrap().len(), 3, "{}", r.json);
}

// ---------------------------------------------------------------- CORS (API6)

#[tokio::test]
async fn api6_any_origin_may_call_the_api_but_never_with_cookies() {
    let (app, _) = with_ada(false).await;
    let r = api(&app, "OPTIONS", "/api/v1/goals", None, None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(r.headers["access-control-allow-origin"], "*");
    assert!(!r.headers.contains_key("access-control-allow-credentials"));
    assert_eq!(api(&app, "GET", "/api/v1/goals", None, None).await.headers["access-control-allow-origin"], "*");
    for path in ["/oauth/token", "/.well-known/oauth-authorization-server"] {
        assert_eq!(api(&app, "OPTIONS", path, None, None).await.headers["access-control-allow-origin"], "*", "{path}");
    }
    // Pages that read the cookie say nothing to other origins.
    for path in ["/goals", "/settings", "/authorize/x", "/oauth/authorize"] {
        assert!(
            !api(&app, "GET", path, None, None).await.headers.contains_key("access-control-allow-origin"),
            "{path}"
        );
    }
}

// ---------------------------------------------------------------- Sign in with fluxo (API5)

const APP: &str = "https://stats.example.com/";
const CB: &str = "https://stats.example.com/cb";

fn pkce() -> (String, String) {
    let verifier = URL_SAFE_NO_PAD.encode([7u8; 32]);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn authorize_url(scope: &str, challenge: &str) -> String {
    format!(
        "/oauth/authorize?response_type=code&client_id={}&redirect_uri={}&scope={}&state=xyz&code_challenge={challenge}&code_challenge_method=S256",
        enc(APP),
        enc(CB),
        enc(scope)
    )
}

fn param(location: &str, key: &str) -> Option<String> {
    let q = location.split_once('?')?.1;
    q.split('&').find_map(|kv| kv.strip_prefix(&format!("{key}="))).map(|v| v.replace("%3A", ":").replace("%2F", "/"))
}

/// Ada allows the app; returns the code.
async fn allow(app: &App, c: &str, scope: &str, challenge: &str) -> String {
    let r = send(app, "GET", &authorize_url(scope, challenge), None, None).await;
    let consent = r.location.expect("to the consent page");
    assert!(consent.starts_with("/authorize/"), "{consent}");
    let page = send(app, "GET", &consent, Some(c), None).await;
    let t = csrf(&page.body);
    let r =
        send(app, "POST", &consent, Some(c), Some(&format!("csrf={t}&answer=allow&password=a+long+enough+password")))
            .await;
    let to = r.location.expect("back to the app");
    assert!(to.starts_with(CB), "{to}");
    assert_eq!(param(&to, "state").as_deref(), Some("xyz"));
    assert_eq!(param(&to, "iss").as_deref(), Some("https://fluxo.test"));
    param(&to, "code").expect("a code")
}

async fn exchange(app: &App, form: &str) -> (StatusCode, serde_json::Value) {
    let r = send(app, "POST", "/oauth/token", None, Some(form)).await;
    (r.status, serde_json::from_str(&r.body).unwrap_or_default())
}

#[tokio::test]
async fn api5_sign_in_with_fluxo_from_consent_to_refresh() {
    let (app, _) = with_ada(false).await;
    let c = sign_in(&app, "ada", None).await;
    let (verifier, challenge) = pkce();
    // The consent page says who asks, for what, and widens form-action for the answer only.
    let consent =
        send(&app, "GET", &authorize_url("goals:read focus:write", &challenge), None, None).await.location.unwrap();
    let page = send(&app, "GET", &consent, Some(&c), None).await;
    assert!(page.body.contains("<b class=\"mono\">stats.example.com</b> wants to use your fluxo account"));
    assert!(page.body.contains("Goals, tasks and risks") && page.body.contains("Focus and Updates"));
    // A wrong password: asked again, nothing allowed.
    let t = csrf(&page.body);
    let r = send(&app, "POST", &consent, Some(&c), Some(&format!("csrf={t}&answer=allow&password=wrong"))).await;
    assert!(r.body.contains("role=\"alert\""), "asked again");
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM oauth_grants").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 0);

    let code = allow(&app, &c, "goals:read focus:write", &challenge).await;
    let base = format!("grant_type=authorization_code&client_id={}&redirect_uri={}&code={code}", enc(APP), enc(CB));
    let (s, j) = exchange(&app, &format!("{base}&code_verifier=wrong-verifier-wrong-verifier-wrong-verifier-x")).await;
    assert_eq!((s, j["error"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_grant")));
    let code = allow(&app, &c, "goals:read focus:write", &challenge).await;
    let base = format!("grant_type=authorization_code&client_id={}&redirect_uri={}&code={code}", enc(APP), enc(CB));
    let (s, j) = exchange(&app, &format!("{base}&code_verifier={verifier}")).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let (access, refresh) =
        (j["access_token"].as_str().unwrap().to_string(), j["refresh_token"].as_str().unwrap().to_string());
    assert!(access.starts_with("fluxo_at_") && refresh.starts_with("fluxo_rt_"));
    assert_eq!(j["expires_in"], 3600);
    assert_eq!(j["scope"], "goals:read focus:write");
    assert_eq!(api(&app, "GET", "/api/v1/goals", Some(&access), None).await.status, StatusCode::OK);
    assert_eq!(api(&app, "GET", "/api/v1/teams", Some(&access), None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(
        api(&app, "GET", "/api/v1/goals", Some(&refresh), None).await.status,
        StatusCode::UNAUTHORIZED,
        "refresh tokens aren't bearer tokens"
    );

    // Settings lists the app with what it may do.
    let s_page = send(&app, "GET", "/settings", Some(&c), None).await.body;
    assert!(s_page.contains("stats.example.com") && s_page.contains("Disconnect"));

    // Refreshing replaces both; a narrower scope may be asked for.
    let refresh_form =
        |rt: &str, extra: &str| format!("grant_type=refresh_token&client_id={}&refresh_token={rt}{extra}", enc(APP));
    let (s, j2) = exchange(&app, &refresh_form(&refresh, "&scope=goals%3Aread")).await;
    assert_eq!(s, StatusCode::OK, "{j2}");
    assert_eq!(j2["scope"], "goals:read");
    let (s, j3) = exchange(&app, &refresh_form(&refresh, "&scope=teams%3Aread")).await;
    assert_eq!((s, j3["error"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_grant")), "used already");
    // That reuse ended the app's access entirely.
    let new_access = j2["access_token"].as_str().unwrap();
    assert_eq!(api(&app, "GET", "/api/v1/goals", Some(new_access), None).await.status, StatusCode::UNAUTHORIZED);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM oauth_grants").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn api5_a_code_used_twice_ends_the_access_it_gave() {
    let (app, _) = with_ada(false).await;
    let c = sign_in(&app, "ada", None).await;
    let (verifier, challenge) = pkce();
    let code = allow(&app, &c, "goals:read", &challenge).await;
    let form = format!(
        "grant_type=authorization_code&client_id={}&redirect_uri={}&code={code}&code_verifier={verifier}",
        enc(APP),
        enc(CB)
    );
    let (s, j) = exchange(&app, &form).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = exchange(&app, &form).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        api(&app, "GET", "/api/v1/goals", Some(j["access_token"].as_str().unwrap()), None).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Secrets are refused: apps have none.
    let (s, j) = exchange(&app, &format!("{form}&client_secret=x")).await;
    assert_eq!((s, j["error"].as_str()), (StatusCode::UNAUTHORIZED, Some("invalid_client")));
}

#[tokio::test]
async fn api5_bad_requests_stay_at_fluxo_and_answers_go_back_to_the_app() {
    let (app, _) = with_ada(false).await;
    let c = sign_in(&app, "ada", None).await;
    let (_, challenge) = pkce();
    // An unusable app address or return address: fluxo's own page, never a redirect.
    for url in [
        authorize_url("goals:read", &challenge).replace(&enc(APP), &enc("http://stats.example.com/")),
        authorize_url("goals:read", &challenge).replace(&enc(CB), &enc("https://evil.example/cb")),
        authorize_url("goals:read", &challenge).replace(&enc(CB), &enc("https://stats.example.com.evil.example/cb")),
    ] {
        let r = send(&app, "GET", &url, None, None).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{url}");
        assert!(r.location.is_none() && r.body.contains("This sign-in link doesn’t work"), "{url}");
    }
    // Other problems go back to the app.
    let r = send(&app, "GET", &authorize_url("admin", &challenge), None, None).await;
    assert_eq!(param(&r.location.unwrap(), "error").as_deref(), Some("invalid_scope"));
    let r = send(
        &app,
        "GET",
        &authorize_url("goals:read", &challenge).replace("&code_challenge_method=S256", ""),
        None,
        None,
    )
    .await;
    assert_eq!(param(&r.location.unwrap(), "error").as_deref(), Some("invalid_request"));
    // Deny, and an answered request can't be answered again.
    let consent = send(&app, "GET", &authorize_url("goals:read", &challenge), None, None).await.location.unwrap();
    let t = csrf(&send(&app, "GET", &consent, Some(&c), None).await.body);
    let r = send(&app, "POST", &consent, Some(&c), Some(&format!("csrf={t}&answer=deny"))).await;
    assert_eq!(param(&r.location.unwrap(), "error").as_deref(), Some("access_denied"));
    let r = send(&app, "GET", &consent, Some(&c), None).await;
    assert!(r.body.contains("This request has expired"));
    // Signed out: sign in first, then back here.
    let consent = send(&app, "GET", &authorize_url("goals:read", &challenge), None, None).await.location.unwrap();
    let r = send(&app, "GET", &consent, None, None).await;
    assert_eq!(r.location.as_deref(), Some("/login"));
    // Discovery.
    let r = api(&app, "GET", "/.well-known/oauth-authorization-server", None, None).await;
    assert_eq!(r.json["token_endpoint"], "https://fluxo.test/oauth/token");
    assert_eq!(r.json["code_challenge_methods_supported"], json!(["S256"]));
}

#[tokio::test]
async fn api5_whoever_finds_a_token_can_revoke_it() {
    let (app, _) = with_ada(false).await;
    let token = token_for(&app, user_id(&app, "ada").await, "profile:read").await;
    let r = send(&app, "POST", "/oauth/revoke", None, Some(&format!("token={token}"))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(api(&app, "GET", "/api/v1/profile", Some(&token), None).await.status, StatusCode::UNAUTHORIZED);
    // Unknown tokens answer the same.
    assert_eq!(send(&app, "POST", "/oauth/revoke", None, Some("token=whatever")).await.status, StatusCode::OK);
}

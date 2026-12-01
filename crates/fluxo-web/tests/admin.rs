//! Phase 6: Administrator roles, goals and tasks without an owner, and deleting an account.

mod common;
use common::*;

use axum::http::StatusCode;

async fn token(app: &App, c: &str, path: &str) -> String {
    csrf(&send(app, "GET", path, Some(c), None).await.body)
}

async fn goal(app: &App, c: &str, title: &str, parent: Option<i64>) -> i64 {
    let t = token(app, c, "/goals/new").await;
    let p = parent.map(|p| p.to_string()).unwrap_or_default();
    let space = everyone(app).await;
    let r = send(
        app,
        "POST",
        "/goals",
        Some(c),
        Some(&format!("csrf={t}&title={}&why=Because&parent={p}&space={space}", enc(title))),
    )
    .await;
    r.location.unwrap().trim_start_matches("/goals/").parse().unwrap()
}

async fn task(app: &App, c: &str, goal: i64, title: &str) -> i64 {
    let t = token(app, c, &format!("/goals/{goal}")).await;
    send(
        app,
        "POST",
        &format!("/goals/{goal}/steps"),
        Some(c),
        Some(&format!("csrf={t}&title={}&kind=task&estimate=2&clarity=high", enc(title))),
    )
    .await;
    newest_node(app).await
}

async fn id_of(app: &App, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE username = ?").bind(name).fetch_one(&app.db).await.unwrap()
}

async fn contributor(app: &App, node: i64, user: i64, since: i64) {
    sqlx::query("INSERT INTO memberships (node_id, user_id, role, status, invited_at, joined_at) VALUES (?, ?, 'contributor', 'active', ?, ?)")
        .bind(node).bind(user).bind(since).bind(since).execute(&app.db).await.unwrap();
}

#[tokio::test]
async fn there_is_always_an_administrator() {
    let (app, _) = with_ada(false).await;
    add_user(&app, "kofi", false).await;
    let ada = sign_in(&app, "ada", None).await;
    let kofi = sign_in(&app, "kofi", None).await;
    let kofi_id = id_of(&app, "kofi").await;
    let ada_id = id_of(&app, "ada").await;
    let t = token(&app, &ada, "/settings").await;
    let kt = token(&app, &kofi, "/settings").await;

    let r = send(&app, "POST", "/settings/admin/role", Some(&kofi), Some(&format!("csrf={kt}&user={kofi_id}&admin=1")))
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "members can't promote themselves");
    let r =
        send(&app, "POST", "/settings/admin/role", Some(&ada), Some(&format!("csrf={t}&user={ada_id}&admin=0"))).await;
    assert_eq!(r.location.as_deref(), Some("/settings?error=last-admin#roles-h"));
    let r =
        send(&app, "POST", "/settings/admin/role", Some(&ada), Some(&format!("csrf={t}&user={kofi_id}&admin=1"))).await;
    let to = r.location.unwrap();
    assert_eq!(to, format!("/settings?done=admin-added&user={kofi_id}#roles-h"));
    let page = send(&app, "GET", to.trim_end_matches("#roles-h"), Some(&ada), None).await.body;
    assert!(page.contains("<b>kofi</b> is now an <b>Administrator</b>."), "the notice names them");
    assert!(
        send(&app, "GET", "/settings", Some(&kofi), None).await.body.contains(r#"id="adm-h""#),
        "kofi is now an Administrator"
    );
    let r =
        send(&app, "POST", "/settings/admin/role", Some(&ada), Some(&format!("csrf={t}&user={ada_id}&admin=0"))).await;
    assert_eq!(
        r.location.as_deref(),
        Some(format!("/settings?done=admin-removed&user={ada_id}#roles-h").as_str()),
        "fine while another remains"
    );
}

#[tokio::test]
async fn d1_t18_deleting_an_account_leaves_teams_and_deletes_the_personal_space() {
    let (app, _) = with_ada(false).await;
    add_user(&app, "kofi", false).await;
    add_user(&app, "lin", false).await;
    let (ada_id, kofi_id, lin_id) = (id_of(&app, "ada").await, id_of(&app, "kofi").await, id_of(&app, "lin").await);
    let ada = sign_in(&app, "ada", None).await;
    let lin = sign_in(&app, "lin", None).await;
    let kofi = sign_in(&app, "kofi", None).await;

    let g = goal(&app, &ada, "Launch", None).await; // ada's, in the team "Everyone"
    contributor(&app, g, kofi_id, 100).await;
    let t_under_g = task(&app, &ada, g, "Schema").await;
    let h = goal(&app, &lin, "Lin goal", None).await; // lin's; ada contributes
    contributor(&app, h, ada_id, 50).await;
    let s = goal(&app, &ada, "Ada goal beneath", Some(h)).await; // ada's, under lin's
    let lonely = goal(&app, &ada, "Lonely", None).await;
    let everyone = everyone(&app).await;
    // A team only ada is in, and a Personal goal.
    let solo = team_with(&app, "Ada solo", None, &[ada_id]).await;
    let t = token(&app, &ada, "/goals/new").await;
    send(
        &app,
        "POST",
        "/goals",
        Some(&ada),
        Some(&format!("csrf={t}&title=Solo+work&why=Because&parent=&space={solo}")),
    )
    .await;
    send(&app, "POST", "/goals", Some(&ada), Some(&format!("csrf={t}&title=Diary&why=Because&parent=&space=personal")))
        .await;
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM nodes").fetch_one(&app.db).await.unwrap();
    assert_eq!(before, 7);

    // Only Administrator: can't leave yet.
    let r = send(&app, "GET", "/settings/delete", Some(&ada), None).await;
    assert!(r.body.contains("You’re the only Administrator"));
    let t = token(&app, &ada, "/settings").await;
    send(&app, "POST", "/settings/admin/role", Some(&ada), Some(&format!("csrf={t}&user={kofi_id}&admin=1"))).await;

    let r = send(&app, "GET", "/settings/delete", Some(&ada), None).await;
    assert!(r.body.contains("You leave <b>Everyone</b>"));
    assert!(r.body.contains("<b>Ada solo</b> is deleted"));
    assert!(r.body.contains("Your Personal space is <b>deleted</b>, with 1 goal or task."));
    let t = csrf(&r.body);
    let r =
        send(&app, "POST", "/settings/delete", Some(&ada), Some(&format!("csrf={t}&confirm=ada&password=wrong"))).await;
    assert!(r.body.contains("That password isn’t right"));
    let r = send(
        &app,
        "POST",
        "/settings/delete",
        Some(&ada),
        Some(&format!("csrf={t}&confirm=Ada&password=a+long+enough+password")),
    )
    .await;
    assert_eq!(r.location.as_deref(), Some("/login"));
    assert_eq!(send(&app, "GET", "/", Some(&ada), None).await.location.as_deref(), Some("/login"), "signed out");
    let r = send(&app, "GET", "/login", None, None).await;
    let (anon, lt) = (r.cookie.unwrap(), csrf(&r.body));
    let r = send(
        &app,
        "POST",
        "/login",
        Some(&anon),
        Some(&format!("csrf={lt}&username=ada&password=a+long+enough+password")),
    )
    .await;
    assert!(r.body.contains("don’t match"), "deleted accounts can't sign in");

    // The team's work stays (T13); the Personal space and the team that ended with ada go (T14, T18).
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM nodes").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 5, "Launch, Schema, Lin goal, Ada goal beneath, Lonely");
    let teams: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM teams").fetch_one(&app.db).await.unwrap();
    assert_eq!(teams, 1, "Ada solo ended");
    let owner = |id: i64| {
        let db = app.db.clone();
        async move {
            sqlx::query_scalar::<_, Option<i64>>("SELECT owner_id FROM nodes WHERE id = ?")
                .bind(id)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    assert_eq!(owner(s).await, Some(lin_id), "the nearest owner above takes it");
    assert_eq!(owner(g).await, None, "no one above: it waits to be claimed");
    assert_eq!(owner(t_under_g).await, None);
    assert_eq!(owner(lonely).await, None);

    // Any member can claim it (T13, P12); kofi hears it needs an owner.
    let f = send(&app, "GET", "/", Some(&kofi), None).await.body;
    assert!(f.contains("3 items in"), "{f}");
    let page = send(&app, "GET", &format!("/teams/{everyone}"), Some(&kofi), None).await;
    assert!(page.body.contains("Without an owner"));
    assert!(page.body.contains(">Launch</a>") && page.body.contains(">Lonely</a>"));
    let kt = csrf(&page.body);
    let r = send(
        &app,
        "POST",
        &format!("/teams/{everyone}"),
        Some(&kofi),
        Some(&format!("csrf={kt}&action=claim&node={g}")),
    )
    .await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{g}?done=claimed").as_str()));
    assert_eq!(owner(g).await, Some(kofi_id));
    assert_eq!(owner(t_under_g).await, None, "only what was claimed");
    assert!(send(&app, "GET", &format!("/goals/{g}"), Some(&kofi), None).await.body.contains("Owner: you"));
    // Lin, too, sees the rest.
    assert!(send(&app, "GET", &format!("/teams/{everyone}"), Some(&lin), None).await.body.contains(">Lonely</a>"));
}

#[tokio::test]
async fn t17_administrators_see_nothing_of_teams() {
    let (app, _) = with_ada(false).await;
    let kofi_id = add_user(&app, "kofi", true).await;
    let ada_id = id_of(&app, "ada").await;
    let ada = sign_in(&app, "ada", None).await;
    let kofi = sign_in(&app, "kofi", None).await;
    let team = team_with(&app, "Ada's team", None, &[ada_id]).await;
    let t = token(&app, &ada, "/goals/new").await;
    let r = send(
        &app,
        "POST",
        "/goals",
        Some(&ada),
        Some(&format!("csrf={t}&title=Secret+plan&why=Because&parent=&space={team}")),
    )
    .await;
    let p: i64 = r.location.unwrap().trim_start_matches("/goals/").parse().unwrap();
    // kofi is an Administrator but not a member: the team, its goals and its name are hidden.
    let settings = send(&app, "GET", "/settings", Some(&kofi), None).await.body;
    assert!(settings.contains(r#"id="adm-h""#));
    assert!(
        !settings.contains("Secret plan") && !settings.contains("Ada's team") && !settings.contains("Ada&#x27;s team")
    );
    assert!(!settings.contains("without an owner"));
    assert_eq!(send(&app, "GET", &format!("/goals/{p}"), Some(&kofi), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(send(&app, "GET", &format!("/teams/{team}"), Some(&kofi), None).await.status, StatusCode::NOT_FOUND);
    let teams = send(&app, "GET", "/teams", Some(&kofi), None).await.body;
    assert!(teams.contains("You’re not in a team yet"));
    // The old Administrator tool for unowned items is gone.
    let kt = csrf(&settings);
    let r =
        send(&app, "POST", "/settings/admin/assign", Some(&kofi), Some(&format!("csrf={kt}&node={p}&username=kofi")))
            .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let _ = kofi_id;
}

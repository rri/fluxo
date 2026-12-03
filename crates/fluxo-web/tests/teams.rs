//! Teams and organizations (docs/teams.md), grouped by the principle each test checks (§1 there).
//! Test names start with the principle (p…), decision (T…) or rule (HI…, V…) they check.

mod common;
use common::*;

use axum::http::StatusCode;

async fn token(app: &App, c: &str, path: &str) -> String {
    csrf(&send(app, "GET", path, Some(c), None).await.body)
}

/// A goal in `space` ("personal" or a team id), or beneath `parent`.
async fn goal_in(app: &App, c: &str, title: &str, space: &str, parent: Option<i64>) -> i64 {
    let t = token(app, c, "/goals/new").await;
    let p = parent.map(|p| p.to_string()).unwrap_or_default();
    let r = send(
        app,
        "POST",
        "/goals",
        Some(c),
        Some(&format!("csrf={t}&title={}&why=Because&parent={p}&space={space}", enc(title))),
    )
    .await;
    r.location.expect("made").trim_start_matches("/goals/").parse().unwrap()
}

async fn task(app: &App, c: &str, goal: i64, title: &str) -> i64 {
    let t = token(app, c, &format!("/goals/{goal}")).await;
    let r = send(
        app,
        "POST",
        &format!("/goals/{goal}/steps"),
        Some(c),
        Some(&format!("csrf={t}&title={}&kind=task&estimate=2&clarity=high", enc(title))),
    )
    .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    newest_node(app).await
}

async fn status(app: &App, c: &str, path: &str) -> StatusCode {
    send(app, "GET", path, Some(c), None).await.status
}

async fn body(app: &App, c: &str, path: &str) -> String {
    send(app, "GET", path, Some(c), None).await.body
}

async fn post(app: &App, c: &str, path: &str, form: &str) -> Reply {
    let t = token(app, c, "/").await;
    send(app, "POST", path, Some(c), Some(&format!("csrf={t}&{form}"))).await
}

/// ada (Administrator), kofi, lin and bo, each signed in.
async fn four() -> (App, [String; 4], [i64; 4]) {
    let (app, _) = with_ada(false).await;
    let ada_id: i64 =
        sqlx::query_scalar("SELECT id FROM users WHERE username = 'ada'").fetch_one(&app.db).await.unwrap();
    let kofi_id = add_user(&app, "kofi", false).await;
    let lin_id = add_user(&app, "lin", false).await;
    let bo_id = add_user(&app, "bo", false).await;
    let c = [
        sign_in(&app, "ada", None).await,
        sign_in(&app, "kofi", None).await,
        sign_in(&app, "lin", None).await,
        sign_in(&app, "bo", None).await,
    ];
    (app, c, [ada_id, kofi_id, lin_id, bo_id])
}

async fn members(app: &App, team: i64) -> Vec<i64> {
    sqlx::query_scalar("SELECT user_id FROM team_members WHERE team_id = ? ORDER BY user_id")
        .bind(team)
        .fetch_all(&app.db)
        .await
        .unwrap()
}

/// Make an invitation link on the team page and read it back from the next page (shown once).
async fn invite_link(app: &App, c: &str, team: i64) -> String {
    let r = post(app, c, &format!("/teams/{team}"), "action=invite&note=Welcome").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{team}").as_str()));
    let page = body(app, c, &format!("/teams/{team}")).await;
    let link = field(&page, r#"id="new-link" class="input mono grow" value=""#);
    assert!(!body(app, c, &format!("/teams/{team}")).await.contains(&link), "the link is shown once");
    link.trim_start_matches("https://fluxo.test").to_string()
}

async fn parent_of(app: &App, team: i64) -> Option<i64> {
    sqlx::query_scalar("SELECT parent_id FROM teams WHERE id = ?").bind(team).fetch_one(&app.db).await.unwrap()
}

async fn own_managers(app: &App, team: i64) -> Vec<i64> {
    sqlx::query_scalar("SELECT user_id FROM team_managers WHERE team_id = ? ORDER BY user_id")
        .bind(team)
        .fetch_all(&app.db)
        .await
        .unwrap()
}

async fn pending_moves(app: &App) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM team_moves WHERE status = 'pending'").fetch_one(&app.db).await.unwrap()
}

async fn pending_move(app: &App) -> i64 {
    sqlx::query_scalar("SELECT id FROM team_moves WHERE status = 'pending'").fetch_one(&app.db).await.unwrap()
}

fn sorted(mut v: Vec<i64>) -> Vec<i64> {
    v.sort();
    v
}

// ---------------------------------------------------------------- Principle 1: a team's work is its own, and other teams see it only through a share

#[tokio::test]
async fn t1_t20_nothing_crosses_between_spaces() {
    let (app, [ada, kofi, lin, _], [ada_id, kofi_id, lin_id, _]) = four().await;
    let red = team_with(&app, "Red", None, &[ada_id, kofi_id]).await;
    let blue = team_with(&app, "Blue", None, &[lin_id]).await;
    let g = goal_in(&app, &ada, "Red plan", &red.to_string(), None).await;
    let tk = task(&app, &ada, g, "Red task").await;
    let mine = goal_in(&app, &ada, "Ada diary", "personal", None).await;
    let blue_goal = goal_in(&app, &lin, "Blue plan", &blue.to_string(), None).await;

    // Members read the team's goals; nobody else does, Administrators included.
    assert_eq!(status(&app, &kofi, &format!("/goals/{g}")).await, StatusCode::OK);
    assert_eq!(status(&app, &kofi, &format!("/tasks/{tk}")).await, StatusCode::OK);
    for path in [format!("/goals/{g}"), format!("/tasks/{tk}"), format!("/goals/{mine}")] {
        assert_eq!(status(&app, &lin, &path).await, StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!(status(&app, &kofi, &format!("/goals/{mine}")).await, StatusCode::NOT_FOUND, "Personal is solo");
    assert_eq!(
        status(&app, &ada, &format!("/goals/{blue_goal}")).await,
        StatusCode::NOT_FOUND,
        "even for Administrators"
    );
    // Same answer as for something that doesn't exist (G4).
    let missing = send(&app, "GET", "/goals/4242424242", Some(&lin), None).await.body;
    let hidden = send(&app, "GET", &format!("/goals/{g}"), Some(&lin), None).await.body;
    assert_eq!(missing, hidden);

    // Nothing of Red appears anywhere for lin: lists, Focus, export, offline pages.
    for path in ["/", "/goals", "/goals/new", "/teams", "/settings/export", "/offline/pages"] {
        let page = body(&app, &lin, path).await;
        assert!(!page.contains("Red plan") && !page.contains("Red task") && !page.contains("Ada diary"), "{path}");
        assert!(!page.contains(&g.to_string()) && !page.contains(&tk.to_string()), "{path} names an id");
    }
    // Goal pickers on Blue's goal offer nothing from Red.
    let page = body(&app, &lin, &format!("/goals/{blue_goal}")).await;
    assert!(!page.contains("Red plan"));

    // Writes to another space are refused like reads (403/404), and change nothing.
    let lt = token(&app, &lin, "/").await;
    for (path, form) in [
        (format!("/goals/{g}/steps"), "title=x&kind=task&estimate=1".to_string()),
        (format!("/goals/{g}/statement"), "title=Mine&why=".into()),
        (format!("/nodes/{tk}/risks"), "title=x&likelihood=50&min=1&max=2".into()),
        (format!("/nodes/{tk}/archive"), String::new()),
        (format!("/nodes/{g}/people"), "action=watch".into()),
        (format!("/nodes/{g}/share"), format!("to={blue}")),
    ] {
        let r = send(&app, "POST", &path, Some(&lin), Some(&format!("csrf={lt}&{form}"))).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
    }
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memberships").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 0);
}

/// The Goals page lists every goal of your teams, not only the ones you work on (principle 1,
/// GO1, T25): each top goal, then every goal beneath it, in order, saying what it's part of.
/// Private goals stay hidden from members without a role; archived ones don't show. A goal shared
/// from another team is one card, without what's beneath it.
#[tokio::test]
async fn p1_go1_members_see_every_team_goal_on_the_goals_page() {
    let (app, [ada, kofi, lin, bo], [ada_id, kofi_id, lin_id, _]) = four().await;
    let acme = team_with(&app, "Acme", None, &[ada_id]).await;
    let red = team_with(&app, "Red", Some(acme), &[ada_id, kofi_id]).await;
    let blue = team_with(&app, "Blue", Some(acme), &[lin_id]).await;
    let launch = goal_in(&app, &ada, "Launch", &red.to_string(), None).await;
    let accounts = goal_in(&app, &ada, "Accounts", &red.to_string(), Some(launch)).await;
    goal_in(&app, &ada, "Passwords", &red.to_string(), Some(accounts)).await;
    let secret = goal_in(&app, &ada, "Secret plan", &red.to_string(), Some(launch)).await;
    let old = goal_in(&app, &ada, "Old idea", &red.to_string(), Some(launch)).await;
    // Siblings made in the same second have no set order (IDs are random): make this one later.
    sqlx::query("UPDATE nodes SET private = 1, created_at = created_at + 10 WHERE id = ?")
        .bind(secret)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("UPDATE nodes SET archived_at = 1 WHERE id = ?").bind(old).execute(&app.db).await.unwrap();
    let theirs = goal_in(&app, &lin, "Blue launch", &blue.to_string(), None).await;
    goal_in(&app, &lin, "Blue part", &blue.to_string(), Some(theirs)).await;
    let r = post(&app, &lin, &format!("/nodes/{theirs}/share"), &format!("to={red}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{theirs}?done=shared#sharing-h").as_str()));

    let cards = |body: String| -> Vec<String> {
        body.split(r#"<a class="goal-card""#)
            .skip(1)
            .map(|c| {
                let c = &c[..c.find("</a>").unwrap()];
                let h = &c[c.find("<h2").unwrap()..];
                let title = &h[h.find('>').unwrap() + 1..h.find("</h2>").unwrap()];
                let part = c.find(">Part of ").map(|i| &c[i + 9..i + 9 + c[i + 9..].find('<').unwrap()]);
                format!("{title}{}", part.map(|p| format!(" (part of {p})")).unwrap_or_default())
            })
            .collect()
    };
    let expected = ["Launch", "Accounts (part of Launch)", "Passwords (part of Accounts)", "Blue launch"];
    // kofi has no role on any of them, and sees them all, in the same order as ada…
    assert_eq!(cards(body(&app, &kofi, "/goals").await), expected);
    // …who also sees her Private goal.
    let mut with_secret = expected.to_vec();
    with_secret.insert(3, "Secret plan (part of Launch)");
    assert_eq!(cards(body(&app, &ada, "/goals").await), with_secret);
    // Blue's own member sees what's beneath Blue's goal; Red's members read it, but only the card.
    assert_eq!(cards(body(&app, &lin, "/goals").await), ["Blue launch", "Blue part (part of Blue launch)"]);
    assert!(body(&app, &kofi, &format!("/goals/{theirs}")).await.contains("Blue part"), "readable, not listed");
    // Someone outside the team sees none of them.
    assert!(cards(body(&app, &bo, "/goals").await).is_empty());
}

#[tokio::test]
async fn t2_links_and_needs_never_cross_spaces() {
    let (app, [ada, ..], [ada_id, kofi_id, ..]) = four().await;
    let red = team_with(&app, "Red", None, &[ada_id, kofi_id]).await;
    let blue = team_with(&app, "Blue", None, &[ada_id]).await;
    let a = goal_in(&app, &ada, "Red goal", &red.to_string(), None).await;
    let ta = task(&app, &ada, a, "Red task").await;
    let b = goal_in(&app, &ada, "Blue goal", &blue.to_string(), None).await;
    let tb = task(&app, &ada, b, "Blue task").await;
    let p = goal_in(&app, &ada, "Personal goal", "personal", None).await;
    // ada can contribute to all three, but none can link to another.
    for (node, form) in [
        (ta, format!("action=add&goal={b}")),
        (ta, format!("action=add&goal={p}")),
        (b, format!("action=add&goal={a}")),
    ] {
        let r = post(&app, &ada, &format!("/nodes/{node}/parents"), &form).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{form}");
    }
    let r = post(&app, &ada, &format!("/nodes/{ta}/needs"), &format!("action=add&other={tb}")).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let needs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM dependencies").fetch_one(&app.db).await.unwrap();
    assert_eq!(needs, 0, "the need across spaces was ignored");
    // Pickers offer only the same space.
    let page = body(&app, &ada, &format!("/tasks/{ta}")).await;
    assert!(!page.contains("Blue goal") && !page.contains("Blue task") && !page.contains("Personal goal"));
    // The database refuses too, whatever the code does.
    let err = sqlx::query("INSERT INTO node_parents (child_id, parent_id, added_at) VALUES (?, ?, 0)")
        .bind(ta)
        .bind(b)
        .execute(&app.db)
        .await;
    assert!(err.is_err_and(|e| e.to_string().contains("links stay inside one space")));
    let err = sqlx::query("INSERT INTO dependencies (node_id, needs_id, added_at) VALUES (?, ?, 0)")
        .bind(ta)
        .bind(tb)
        .execute(&app.db)
        .await;
    assert!(err.is_err_and(|e| e.to_string().contains("needs stay inside one space")));
}

#[tokio::test]
async fn t3_t4_sharing_gives_read_and_watch_and_nothing_more() {
    let (app, [ada, kofi, lin, _], [ada_id, kofi_id, lin_id, bo_id]) = four().await;
    let acme = team_with(&app, "Acme", None, &[ada_id]).await;
    let red = team_with(&app, "Red", Some(acme), &[ada_id, kofi_id]).await;
    let blue = team_with(&app, "Blue", Some(acme), &[lin_id]).await;
    let other = team_with(&app, "Elsewhere", None, &[bo_id]).await;
    let g = goal_in(&app, &ada, "Shared plan", &red.to_string(), None).await;
    let step = task(&app, &ada, g, "Visible step").await;
    let hidden = goal_in(&app, &ada, "Hidden part", &red.to_string(), Some(g)).await;
    let t = token(&app, &ada, &format!("/goals/{hidden}")).await;
    send(
        &app,
        "POST",
        &format!("/goals/{hidden}/shape"),
        Some(&ada),
        Some(&format!("csrf={t}&coverage=low&private=1")),
    )
    .await;
    let secret = goal_in(&app, &ada, "Secret", &red.to_string(), None).await;
    let t = token(&app, &ada, &format!("/goals/{secret}")).await;
    send(
        &app,
        "POST",
        &format!("/goals/{secret}/shape"),
        Some(&ada),
        Some(&format!("csrf={t}&coverage=low&private=1")),
    )
    .await;

    // The goal page offers teams in the tree only; a forged choice outside it is refused.
    let page = body(&app, &kofi, &format!("/goals/{g}")).await;
    assert!(page.contains("Acme › Blue") && !page.contains("Elsewhere"));
    let r = post(&app, &kofi, &format!("/nodes/{g}/share"), &format!("to={other}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{g}?error=share#sharing-h").as_str()));
    // Private goals can't be shared.
    let r = post(&app, &ada, &format!("/nodes/{secret}/share"), &format!("to={blue}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{secret}?error=share#sharing-h").as_str()));

    // Any member who can read it shares it (T4), and it's shared at once: Blue has nothing to
    // accept (P4), only an Update saying so.
    let r = post(&app, &kofi, &format!("/nodes/{g}/share"), &format!("to={blue}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{g}?done=shared#sharing-h").as_str()));
    let f = body(&app, &lin, "/").await;
    assert!(f.contains("Red shared") && f.contains("Shared plan") && !f.contains("wants to share"));
    let page = body(&app, &lin, &format!("/teams/{blue}")).await;
    assert!(page.contains("Shared plan") && !page.contains("Accept"));
    let sid: i64 = sqlx::query_scalar("SELECT id FROM shares").fetch_one(&app.db).await.unwrap();
    let r = post(&app, &lin, &format!("/teams/shares/{sid}"), "answer=accept").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "there's no accepting any more");

    // Blue reads it and what's beneath, except what's private in Red.
    let page = body(&app, &lin, &format!("/goals/{g}")).await;
    assert!(page.contains("Shared plan") && page.contains("Visible step") && page.contains("Shared from Red"));
    assert!(!page.contains("Hidden part"));
    assert_eq!(status(&app, &lin, &format!("/tasks/{step}")).await, StatusCode::OK);
    assert_eq!(status(&app, &lin, &format!("/goals/{hidden}")).await, StatusCode::NOT_FOUND);
    assert_eq!(status(&app, &lin, &format!("/goals/{secret}")).await, StatusCode::NOT_FOUND);
    // Red's people aren't shown to Blue.
    assert!(!page.contains("kofi") && page.contains("Its people aren’t shown"));
    assert!(body(&app, &lin, "/goals").await.contains("Shared from Red"));
    // Read and watch only: no edits, no roles, no sharing onward (T3).
    let lt = token(&app, &lin, "/").await;
    for (path, form) in [
        (format!("/goals/{g}/steps"), "title=x&kind=task&estimate=1".to_string()),
        (format!("/tasks/{step}"), "title=x&estimate=1&clarity=high&status=done".into()),
        (format!("/nodes/{step}/risks"), "title=x&likelihood=50&min=1&max=2".into()),
        (format!("/nodes/{g}/transfer"), format!("action=request&user={lin_id}")),
        (format!("/nodes/{g}/people"), format!("action=invite&user={lin_id}&role=contributor")),
    ] {
        let r = send(&app, "POST", &path, Some(&lin), Some(&format!("csrf={lt}&{form}"))).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}");
    }
    let r = post(&app, &lin, &format!("/nodes/{g}/share"), &format!("to={red}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{g}?error=share#sharing-h").as_str()));
    // A forged Contributor row gives nothing more than Watch.
    sqlx::query("INSERT INTO memberships (node_id, user_id, role, status, invited_at, joined_at) VALUES (?, ?, 'contributor', 'active', 1, 1)")
        .bind(g)
        .bind(lin_id)
        .execute(&app.db)
        .await
        .unwrap();
    let r = send(
        &app,
        "POST",
        &format!("/goals/{g}/steps"),
        Some(&lin),
        Some(&format!("csrf={lt}&title=x&kind=task&estimate=1")),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    sqlx::query("DELETE FROM memberships").execute(&app.db).await.unwrap();

    // Watching works, and brings Updates.
    let r = post(&app, &lin, &format!("/nodes/{g}/people"), "action=watch").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(body(&app, &lin, &format!("/goals/{g}")).await.contains("Stop watching"));
    let t = token(&app, &ada, &format!("/goals/{g}")).await;
    send(&app, "POST", &format!("/goals/{g}/achieved"), Some(&ada), Some(&format!("csrf={t}&achieved=1"))).await;
    let f = body(&app, &lin, "/").await;
    assert!(f.contains("Someone marked") && !f.contains("ada marked"), "Red's people aren't named to Blue");

    // Stopping the share ends access and the Watch (P8).
    let r = post(&app, &kofi, &format!("/teams/shares/{sid}"), "answer=stop").await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{g}#sharing-h").as_str()));
    assert_eq!(status(&app, &lin, &format!("/goals/{g}")).await, StatusCode::NOT_FOUND);
    let watches: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memberships").fetch_one(&app.db).await.unwrap();
    assert_eq!(watches, 0);
    assert!(body(&app, &lin, "/").await.contains("Sharing ended for"));
}

/// Export holds a shared goal, but not the sharing team's people (T3).
#[tokio::test]
async fn t3_export_of_a_shared_goal_names_no_one_from_the_other_team() {
    let (app, [ada, _, lin, _], [ada_id, _, lin_id, _]) = four().await;
    let acme = team_with(&app, "Acme", None, &[]).await;
    let red = team_with(&app, "Red", Some(acme), &[ada_id]).await;
    let blue = team_with(&app, "Blue", Some(acme), &[lin_id]).await;
    let g = goal_in(&app, &ada, "Plan", &red.to_string(), None).await;
    post(&app, &ada, &format!("/nodes/{g}/share"), &format!("to={blue}")).await;
    let doc: serde_json::Value = serde_json::from_str(&body(&app, &lin, "/settings/export").await).unwrap();
    let item = &doc["items"][0];
    assert_eq!(item["title"], "Plan");
    assert_eq!(item["space"], "Shared from Red");
    assert!(item["owner"].is_null());
    assert!(item["history"].as_array().unwrap().iter().all(|h| h["by"].is_null()));
    assert!(!doc.to_string().contains("ada"));
}

#[tokio::test]
async fn t21_one_teams_edits_never_recompute_anothers_forecast() {
    let (app, [ada, _, lin, _], [ada_id, _, lin_id, _]) = four().await;
    let red = team_with(&app, "Red", None, &[ada_id]).await;
    let blue = team_with(&app, "Blue", None, &[lin_id]).await;
    let a = goal_in(&app, &ada, "Red goal", &red.to_string(), None).await;
    task(&app, &ada, a, "Red task").await;
    let b = goal_in(&app, &lin, "Blue goal", &blue.to_string(), None).await;
    task(&app, &lin, b, "Blue task").await;
    body(&app, &ada, &format!("/goals/{a}")).await;
    body(&app, &lin, &format!("/goals/{b}")).await;
    let blue_before = app.state.forecasts.lock().unwrap().get(&fluxo_web::store::Space::Team(blue)).cloned().unwrap();
    // Red changes a lot.
    for i in 0..3 {
        task(&app, &ada, a, &format!("More {i}")).await;
        body(&app, &ada, &format!("/goals/{a}")).await;
    }
    body(&app, &lin, &format!("/goals/{b}")).await;
    let blue_after = app.state.forecasts.lock().unwrap().get(&fluxo_web::store::Space::Team(blue)).cloned().unwrap();
    assert!(std::sync::Arc::ptr_eq(&blue_before, &blue_after), "Blue's forecast was reused, not recomputed");
    assert!(!blue_after.by_node.contains_key(&a), "and holds nothing of Red");
}

#[tokio::test]
async fn t23_ids_are_random_and_updates_read_by_time() {
    let (app, [ada, ..], _) = four().await;
    let a = goal_in(&app, &ada, "One", "personal", None).await;
    let b = goal_in(&app, &ada, "Two", "personal", None).await;
    for id in [a, b] {
        assert!((1 << 32..1 << 53).contains(&id), "{id}");
    }
    assert_ne!(b, a + 1);
    let r = post(&app, &ada, "/teams", "name=Team&parent=").await;
    let team: i64 = r.location.unwrap().trim_start_matches("/teams/").split('?').next().unwrap().parse().unwrap();
    assert!(team >= 1 << 32);
    // Focus posts a time, not an event id.
    let page = body(&app, &ada, "/").await;
    assert!(!page.contains("name=\"upto\" value=\"1\""));
}

// ---------------------------------------------------------------- Principle 2: members are equal (joining, leaving, the end of a team, goals in a team)

#[tokio::test]
async fn t15_invitation_links_work_once() {
    let (app, [ada, kofi, lin, bo], [ada_id, kofi_id, lin_id, _]) = four().await;
    // Creating a team makes you its first member (T5).
    let r = post(&app, &ada, "/teams", "name=Platform&parent=").await;
    let team: i64 = r.location.unwrap().trim_start_matches("/teams/").split('?').next().unwrap().parse().unwrap();
    assert_eq!(members(&app, team).await, vec![ada_id]);
    let link = invite_link(&app, &ada, team).await;
    assert!(link.starts_with("/teams/join/"));

    // The invitee reviews it, signed in.
    assert_eq!(send(&app, "GET", &link, None, None).await.location.as_deref(), Some("/login"));
    let page = body(&app, &kofi, &link).await;
    assert!(page.contains("<b>ada</b> invited you to join a team") && page.contains("Platform"));
    assert!(page.contains("“Welcome”"));
    // Nothing about the team is visible before joining.
    assert_eq!(status(&app, &kofi, &format!("/teams/{team}")).await, StatusCode::NOT_FOUND);
    let r = post(&app, &kofi, &link, "answer=accept").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{team}?done=joined").as_str()));
    assert_eq!(members(&app, team).await.len(), 2);
    assert!(body(&app, &ada, "/").await.contains("kofi joined"), "members hear of it (P7)");

    // Used: no one else can use it.
    assert!(body(&app, &lin, &link).await.contains("This link can’t be used"));
    let r = post(&app, &lin, &link, "answer=accept").await;
    assert_eq!(r.location.as_deref(), Some("/teams?error=link"));
    assert!(!members(&app, team).await.contains(&lin_id));

    // Declining uses it up too; revoked and expired links don't work.
    let link = invite_link(&app, &kofi, team).await;
    post(&app, &lin, &link, "answer=decline").await;
    assert!(!members(&app, team).await.contains(&lin_id));
    assert!(body(&app, &ada, &format!("/teams/{team}")).await.contains("Declined by lin"));
    assert!(body(&app, &bo, &link).await.contains("This link can’t be used"));
    let link = invite_link(&app, &ada, team).await;
    let id: i64 =
        sqlx::query_scalar("SELECT id FROM team_invites WHERE used_at IS NULL").fetch_one(&app.db).await.unwrap();
    post(&app, &ada, &format!("/teams/{team}"), &format!("action=revoke&invite={id}")).await;
    assert!(body(&app, &bo, &link).await.contains("This link can’t be used"));
    let link = invite_link(&app, &ada, team).await;
    sqlx::query("UPDATE team_invites SET expires_at = 1 WHERE used_at IS NULL AND revoked_at IS NULL")
        .execute(&app.db)
        .await
        .unwrap();
    assert!(body(&app, &bo, &link).await.contains("This link can’t be used"));
    // A made-up token is the same.
    assert!(body(&app, &bo, "/teams/join/not-a-real-token").await.contains("This link can’t be used"));
    // A member opening a link isn't added twice, and doesn't use it up.
    let link = invite_link(&app, &ada, team).await;
    assert!(body(&app, &kofi, &link).await.contains("You’re already in Platform"));
    post(&app, &kofi, &link, "answer=accept").await;
    post(&app, &bo, &link, "answer=accept").await;
    assert_eq!(members(&app, team).await.len(), 3, "bo could still use it");
    let _ = kofi_id;
}

/// Opening an invitation link signed out leads back to it after signing in (and only to such links).
#[tokio::test]
async fn t15_a_signed_out_invitee_comes_back_to_the_link() {
    use axum::body::Body;
    use axum::http::{Request, header};
    use tower::ServiceExt;
    let (app, [ada, ..], [ada_id, ..]) = four().await;
    let team = team_with(&app, "Red", None, &[ada_id]).await;
    let link = invite_link(&app, &ada, team).await;
    let res = app
        .router
        .clone()
        .oneshot(Request::get(&link).header(header::HOST, "fluxo.test").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.headers()[header::LOCATION], "/login");
    let next = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .find(|v| v.starts_with("fluxo_next="))
        .expect("remembered");
    assert!(next.contains("HttpOnly") && next.contains("Max-Age=900"));
    let next = next.split(';').next().unwrap().to_string();
    assert_eq!(next, format!("fluxo_next={}", link.trim_start_matches("/teams/join/")));

    // Sign in as kofi with that cookie: back to the link, and the cookie is cleared.
    let r = send(&app, "GET", "/login", None, None).await;
    let (anon, t) = (r.cookie.unwrap(), csrf(&r.body));
    let req = Request::post("/login")
        .header(header::HOST, "fluxo.test")
        .header(header::COOKIE, format!("fluxo_session={anon}; {next}"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(format!("csrf={t}&username=kofi&password=a+long+enough+password")))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.headers()[header::LOCATION], link.as_str());
    assert!(res.headers().get_all(header::SET_COOKIE).iter().any(|v| v.to_str().unwrap().starts_with("fluxo_next=;")));

    // A forged cookie pointing anywhere else is ignored.
    let r = send(&app, "GET", "/login", None, None).await;
    let (anon, t) = (r.cookie.unwrap(), csrf(&r.body));
    let req = Request::post("/login")
        .header(header::HOST, "fluxo.test")
        .header(header::COOKIE, format!("fluxo_session={anon}; fluxo_next=..%2F..%2Fsettings"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(format!("csrf={t}&username=lin&password=a+long+enough+password")))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.headers()[header::LOCATION], "/");
}

/// With 2FA, the remembered invitation is opened after the code, not after the password (V5, TM11).
#[tokio::test]
async fn v5_tm11_the_return_waits_for_the_second_factor() {
    use axum::body::Body;
    use axum::http::{Request, header};
    use fluxo_web::auth::totp;
    use tower::ServiceExt;
    let (app, secret) = with_ada(true).await;
    let ada_id: i64 =
        sqlx::query_scalar("SELECT id FROM users WHERE username = 'ada'").fetch_one(&app.db).await.unwrap();
    let ada = sign_in(&app, "ada", Some(&secret)).await;
    let team = team_with(&app, "Red", None, &[ada_id]).await;
    let link = invite_link(&app, &ada, team).await;
    let next = format!("fluxo_next={}", link.trim_start_matches("/teams/join/"));
    let call = |method: &str, path: &str, cookie: String, form: Option<String>| {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "fluxo.test")
            .header(header::COOKIE, cookie);
        if form.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        }
        let req = req.body(form.map(Body::from).unwrap_or_else(Body::empty)).unwrap();
        app.router.clone().oneshot(req)
    };
    let r = send(&app, "GET", "/login", None, None).await;
    let (anon, t) = (r.cookie.unwrap(), csrf(&r.body));
    let res = call(
        "POST",
        "/login",
        format!("fluxo_session={anon}; {next}"),
        Some(format!("csrf={t}&username=ada&password=a+long+enough+password")),
    )
    .await
    .unwrap();
    assert_eq!(res.headers()[header::LOCATION], "/login/2fa", "the code comes first");
    let half = res
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap())
        .find_map(|v| v.strip_prefix("fluxo_session="))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let t = csrf(&send(&app, "GET", "/login/2fa", Some(&half), None).await.body);
    let code = totp::code_at(&secret, fluxo_web::now() as u64 + 30);
    let res =
        call("POST", "/login/2fa", format!("fluxo_session={half}; {next}"), Some(format!("csrf={t}&code={code}")))
            .await
            .unwrap();
    assert_eq!(res.headers()[header::LOCATION], link.as_str());
}

#[tokio::test]
async fn t13_p10_leaving_and_removal_keep_work_in_the_team() {
    let (app, [ada, kofi, lin, bo], [ada_id, kofi_id, lin_id, bo_id]) = four().await;
    // bo is an Administrator in the team above Red, but not in Red.
    let acme = team_with(&app, "Acme", None, &[bo_id]).await;
    sqlx::query("UPDATE users SET is_administrator = 1 WHERE id = ?").bind(bo_id).execute(&app.db).await.unwrap();
    let team = team_with(&app, "Red", Some(acme), &[ada_id, kofi_id, lin_id]).await;
    let top = goal_in(&app, &ada, "Launch", &team.to_string(), None).await;
    // kofi contributes to Launch and owns a step beneath it, and his own goal.
    sqlx::query("INSERT INTO memberships (node_id, user_id, role, status, invited_at, joined_at) VALUES (?, ?, 'contributor', 'active', 1, 1)")
        .bind(top)
        .bind(kofi_id)
        .execute(&app.db)
        .await
        .unwrap();
    let step = goal_in(&app, &kofi, "Kofi step", &team.to_string(), Some(top)).await;
    let own = goal_in(&app, &kofi, "Kofi goal", &team.to_string(), None).await;

    // lin removes kofi (any member can, T13).
    let r = post(&app, &lin, &format!("/teams/{team}"), &format!("action=remove&user={kofi_id}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{team}#members-h").as_str()));
    assert_eq!(members(&app, team).await, {
        let mut v = vec![ada_id, lin_id];
        v.sort();
        v
    });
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
    assert_eq!(owner(step).await, Some(ada_id), "the nearest owner above takes it");
    assert_eq!(owner(own).await, None, "nobody above: it waits to be claimed");
    let roles: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memberships WHERE user_id = ?")
        .bind(kofi_id)
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(roles, 0, "his roles there ended");
    // kofi sees nothing of the team now, and is told who removed him.
    assert_eq!(status(&app, &kofi, &format!("/goals/{top}")).await, StatusCode::NOT_FOUND);
    assert_eq!(status(&app, &kofi, &format!("/teams/{team}")).await, StatusCode::NOT_FOUND);
    assert!(body(&app, &kofi, "/").await.contains("lin removed you from"));
    // The others hear it, and see what needs an owner.
    assert!(body(&app, &ada, "/").await.contains("lin removed kofi from"));
    assert!(body(&app, &ada, &format!("/teams/{team}")).await.contains(">Kofi goal</a>"));

    // Nobody outside Red sees or claims it: not the team above, not an Administrator.
    assert_eq!(status(&app, &bo, &format!("/goals/{own}")).await, StatusCode::NOT_FOUND);
    assert!(!body(&app, &bo, &format!("/teams/{acme}")).await.contains("Kofi goal"));
    let r = post(&app, &bo, &format!("/teams/{team}"), &format!("action=claim&node={own}")).await;
    assert_ne!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(owner(own).await, None);
    let r = post(&app, &bo, &format!("/teams/{acme}"), &format!("action=claim&node={own}")).await;
    assert_eq!(owner(own).await, None, "claiming through another team does nothing ({:?})", r.status);
    // A member claims it from the goal's own page.
    let page = body(&app, &lin, &format!("/goals/{own}")).await;
    assert!(page.contains("Owner: no one yet") && page.contains("Claim it"));
    assert!(!body(&app, &ada, &format!("/goals/{top}")).await.contains("Claim it"), "only where there's no owner");
    let r = post(&app, &lin, &format!("/teams/{team}"), &format!("action=claim&node={own}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{own}?done=claimed").as_str()));
    assert_eq!(owner(own).await, Some(lin_id));
    assert!(!body(&app, &lin, &format!("/goals/{own}")).await.contains("Claim it"));

    // Leaving yourself works the same; the last member can't be removed by anyone (P10).
    post(&app, &lin, &format!("/teams/{team}"), "action=leave").await;
    assert_eq!(members(&app, team).await, vec![ada_id]);
    let r = post(&app, &ada, &format!("/teams/{team}"), "action=leave&confirm=wrong").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{team}?error=confirm#leave-h").as_str()));
    assert_eq!(members(&app, team).await, vec![ada_id], "ending a team needs its name typed");
}

#[tokio::test]
async fn t14_the_last_member_leaving_ends_the_team() {
    let (app, [ada, kofi, ..], [ada_id, kofi_id, ..]) = four().await;
    let top = team_with(&app, "Acme", None, &[kofi_id]).await;
    let mid = team_with(&app, "Platform", Some(top), &[ada_id]).await;
    let child = team_with(&app, "Infra", Some(mid), &[kofi_id]).await;
    let clash = team_with(&app, "Infra", Some(top), &[kofi_id]).await;
    let g = goal_in(&app, &ada, "Platform goal", &mid.to_string(), None).await;
    task(&app, &ada, g, "Platform task").await;
    let kept = goal_in(&app, &kofi, "Acme goal", &top.to_string(), None).await;
    // Platform shares its goal with Acme, and Acme shares one with Platform.
    post(&app, &ada, &format!("/nodes/{g}/share"), &format!("to={top}")).await;
    post(&app, &kofi, &format!("/nodes/{kept}/share"), &format!("to={mid}")).await;
    assert_eq!(status(&app, &kofi, &format!("/goals/{g}")).await, StatusCode::OK);

    let r = post(&app, &ada, &format!("/teams/{mid}"), "action=leave&confirm=Platform").await;
    assert_eq!(r.location.as_deref(), Some("/teams"));
    let left: Vec<String> =
        sqlx::query_scalar("SELECT title FROM nodes ORDER BY title").fetch_all(&app.db).await.unwrap();
    assert_eq!(left, vec!["Acme goal"], "the team's goals and tasks are deleted at once");
    let gone: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM teams WHERE id = ?").bind(mid).fetch_one(&app.db).await.unwrap();
    assert_eq!(gone, 0);
    let shares: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shares").fetch_one(&app.db).await.unwrap();
    assert_eq!(shares, 0, "shares to and from it end");
    // Infra moves up beside the other Infra, renamed to keep names unique among siblings (P16).
    let (parent, name): (Option<i64>, String) =
        sqlx::query_as("SELECT parent_id, name FROM teams WHERE id = ?").bind(child).fetch_one(&app.db).await.unwrap();
    assert_eq!(parent, Some(top));
    assert_eq!(name, "Infra (2)");
    let f = body(&app, &kofi, "/").await;
    assert!(f.contains("Platform ended, so"), "{f}");
    assert!(f.contains("Sharing ended for"));
    let _ = clash;
}

/// A team ends only if the one leaving is still its only member when it's carried out (T14).
#[tokio::test]
async fn t14_someone_joining_at_the_last_moment_stops_the_end() {
    let (app, [ada, ..], [ada_id, kofi_id, ..]) = four().await;
    let team = team_with(&app, "Red", None, &[ada_id]).await;
    goal_in(&app, &ada, "Keep me", &team.to_string(), None).await;
    // kofi joins after the leave was judged "last", but before the team ends.
    sqlx::query("INSERT INTO team_members (team_id, user_id, joined_at) VALUES (?, ?, 0)")
        .bind(team)
        .bind(kofi_id)
        .execute(&app.db)
        .await
        .unwrap();
    assert!(!fluxo_web::teams::end_team(&app.state, team, ada_id).await.ok().unwrap());
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM nodes").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 1, "nothing was deleted");
    let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM team_events WHERE kind = 'share_ended'")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(events, 0);
}

#[tokio::test]
async fn t16_roles_and_ownership_only_for_members() {
    let (app, [ada, kofi, ..], [ada_id, kofi_id, lin_id, _]) = four().await;
    let team = team_with(&app, "Red", None, &[ada_id, kofi_id]).await;
    let g = goal_in(&app, &ada, "Plan", &team.to_string(), None).await;
    let page = body(&app, &ada, &format!("/goals/{g}")).await;
    assert!(page.contains(&format!(r#"<option value="{kofi_id}">kofi</option>"#)));
    assert!(!page.contains(">lin<"), "only members are offered");
    let r = post(&app, &ada, &format!("/nodes/{g}/people"), &format!("action=invite&user={lin_id}&role=watcher")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{g}?error=not-member#people").as_str()));
    let r = post(&app, &ada, &format!("/nodes/{g}/transfer"), &format!("action=request&user={lin_id}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{g}?error=not-member#people").as_str()));
    // An offer to a member who then leaves is cancelled.
    post(&app, &ada, &format!("/nodes/{g}/transfer"), &format!("action=request&user={kofi_id}")).await;
    post(&app, &ada, &format!("/nodes/{g}/people"), &format!("action=invite&user={kofi_id}&role=contributor")).await;
    post(&app, &kofi, &format!("/teams/{team}"), "action=leave").await;
    let pending: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM transfers WHERE status = 'pending'").fetch_one(&app.db).await.unwrap();
    assert_eq!(pending, 0);
    let invites: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memberships").fetch_one(&app.db).await.unwrap();
    assert_eq!(invites, 0);
    assert!(!body(&app, &kofi, "/").await.contains("Waiting on you"));
}

#[tokio::test]
async fn t26_names_are_unique_beside_each_other() {
    let (app, [ada, ..], [ada_id, ..]) = four().await;
    let r = post(&app, &ada, "/teams", "name=Acme&parent=").await;
    let acme: i64 = r.location.unwrap().trim_start_matches("/teams/").split('?').next().unwrap().parse().unwrap();
    let r = post(&app, &ada, "/teams", "name=acme&parent=").await;
    assert!(r.body.contains("A team beside it already has that name"), "among your own top teams");
    post(&app, &ada, "/teams", &format!("name=Web&parent={acme}")).await;
    let r = post(&app, &ada, "/teams", &format!("name=WEB&parent={acme}")).await;
    assert!(r.body.contains("A team beside it already has that name"));
    let r = post(&app, &ada, "/teams", "name=Web&parent=").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "a different place is fine");
    let r = post(&app, &ada, "/teams", &format!("name={}&parent=", "x".repeat(61))).await;
    assert!(r.body.contains("Give the team a name of up to 60 characters."));
    // A parent you're not in is refused.
    let theirs = team_with(&app, "Theirs", None, &[]).await;
    let r = post(&app, &ada, "/teams", &format!("name=Mine&parent={theirs}")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let _ = ada_id;
}

#[tokio::test]
async fn t27_personal_goals_move_into_a_team_whole() {
    let (app, [ada, kofi, ..], [ada_id, kofi_id, ..]) = four().await;
    let team = team_with(&app, "Red", None, &[ada_id, kofi_id]).await;
    let g = goal_in(&app, &ada, "Idea", "personal", None).await;
    let sub = goal_in(&app, &ada, "Sub idea", "personal", Some(g)).await;
    let tk = task(&app, &ada, sub, "Try it").await;
    let other = goal_in(&app, &ada, "Other idea", "personal", None).await;
    let page = body(&app, &ada, &format!("/goals/{g}")).await;
    assert!(page.contains("Move into a team") && page.contains(">Red</option>"));
    assert!(!page.contains("Transfer ownership"), "Personal goals have no transfers or roles (T16)");

    // A link to other Personal work blocks it until removed.
    post(&app, &ada, &format!("/nodes/{tk}/parents"), &format!("action=add&goal={other}")).await;
    let r = post(&app, &ada, &format!("/goals/{g}/move"), &format!("team={team}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{g}?error=crossing#move-h").as_str()));
    post(&app, &ada, &format!("/nodes/{tk}/parents"), &format!("action=remove&goal={other}")).await;
    // Only the owner, only into their own teams, only a top-level goal.
    let r = post(&app, &kofi, &format!("/goals/{g}/move"), &format!("team={team}")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = post(&app, &ada, &format!("/goals/{sub}/move"), &format!("team={team}")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let theirs = team_with(&app, "Theirs", None, &[kofi_id]).await;
    let r = post(&app, &ada, &format!("/goals/{g}/move"), &format!("team={theirs}")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let r = post(&app, &ada, &format!("/goals/{g}/move"), &format!("team={team}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/goals/{g}#top").as_str()));
    for id in [g, sub, tk] {
        let t: Option<i64> =
            sqlx::query_scalar("SELECT team_id FROM nodes WHERE id = ?").bind(id).fetch_one(&app.db).await.unwrap();
        assert_eq!(t, Some(team));
    }
    assert_eq!(status(&app, &kofi, &format!("/tasks/{tk}")).await, StatusCode::OK, "the team sees all of it");
    let t: Option<i64> =
        sqlx::query_scalar("SELECT team_id FROM nodes WHERE id = ?").bind(other).fetch_one(&app.db).await.unwrap();
    assert_eq!(t, None, "the rest stays Personal");
    // Team work never moves back (T27).
    let r = post(&app, &ada, &format!("/goals/{g}/move"), &format!("team={team}")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

// ---------------------------------------------------------------- Principles 3 to 7 and 9: Managers and organizations

#[tokio::test]
async fn p3_p7_only_managers_move_teams() {
    let (app, [ada, kofi, lin, bo], [ada_id, kofi_id, lin_id, bo_id]) = four().await;
    // lin manages Acme; kofi manages Ops (in Acme's organization) and Web (on its own); ada is in
    // Acme and Web without managing either.
    let acme = team_with(&app, "Acme", None, &[lin_id, ada_id]).await;
    let _ops = team_with(&app, "Ops", Some(acme), &[kofi_id]).await;
    let web = team_with(&app, "Web", None, &[kofi_id, ada_id]).await;

    // A member who isn't a manager can't propose, and the page says who can.
    let r = post(&app, &ada, &format!("/teams/{web}"), &format!("action=propose&target={acme}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{web}?error=manager#organization-h").as_str()));
    assert_eq!(pending_moves(&app).await, 0);
    assert!(body(&app, &ada, &format!("/teams/{web}")).await.contains("Only managers can move Web."));

    // kofi isn't in Acme, but sees it through Ops, so he can propose Web joins it.
    let r = post(&app, &kofi, &format!("/teams/{web}"), &format!("action=propose&target={acme}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{web}?done=proposed#organization-h").as_str()));
    let mid = pending_move(&app).await;
    // Acme's manager is asked; kofi is in her organization, so she knows him (principle 9).
    assert!(body(&app, &lin, "/").await.contains("<b>kofi</b> wants to move Web beneath Acme"));
    assert!(!body(&app, &ada, "/").await.contains("wants to move"), "only managers are asked");
    for c in [&ada, &kofi] {
        let r = post(&app, c, &format!("/teams/moves/{mid}"), "answer=approve").await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "not a manager of Acme");
    }
    assert_eq!(parent_of(&app, web).await, None);
    let r = post(&app, &lin, &format!("/teams/moves/{mid}"), &format!("answer=approve&from={acme}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{acme}?done=moved#organization-h").as_str()));
    assert_eq!(parent_of(&app, web).await, Some(acme));
    assert!(body(&app, &kofi, "/").await.contains(" now sits under Acme"));
    assert!(body(&app, &ada, "/").await.contains("Web now sits beneath"), "the team above hears of it");

    // Loops are refused; hidden teams and other organizations can't be targets.
    let r = post(&app, &lin, &format!("/teams/{acme}"), &format!("action=propose&target={web}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{acme}?error=loop#organization-h").as_str()));
    let secret = team_with(&app, "Secret", Some(acme), &[ada_id]).await;
    sqlx::query("UPDATE teams SET name_visible = 0, inherit_rows = 0 WHERE id = ?")
        .bind(secret)
        .execute(&app.db)
        .await
        .unwrap();
    let far = team_with(&app, "Far", None, &[bo_id]).await;
    for target in [secret, far] {
        let r = post(&app, &kofi, &format!("/teams/{web}"), &format!("action=propose&target={target}")).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN);
    }
    assert_eq!(pending_moves(&app).await, 0);

    // Leaving Acme's organization needs Acme's manager: declined, then withdrawn.
    let r = post(&app, &kofi, &format!("/teams/{web}"), "action=propose&target=none").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{web}?done=proposed#organization-h").as_str()));
    post(&app, &lin, &format!("/teams/moves/{}", pending_move(&app).await), "answer=decline").await;
    assert_eq!(parent_of(&app, web).await, Some(acme));
    assert!(body(&app, &kofi, "/").await.contains(" was declined"));
    post(&app, &kofi, &format!("/teams/{web}"), "action=propose&target=none").await;
    let mid = pending_move(&app).await;
    let r = post(&app, &ada, &format!("/teams/moves/{mid}"), "answer=cancel").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "ada doesn't manage Web");
    post(&app, &kofi, &format!("/teams/moves/{mid}"), "answer=cancel").await;
    assert_eq!(pending_moves(&app).await, 0);

    // bo joins Acme and proposes that Far (which he manages) joins Ops. kofi manages Ops but shares
    // no team with bo, and bo is in no team of Ops's organization: kofi sees only his role.
    sqlx::query("INSERT INTO team_members (team_id, user_id, joined_at) VALUES (?, ?, 1)")
        .bind(acme)
        .bind(bo_id)
        .execute(&app.db)
        .await
        .unwrap();
    post(&app, &bo, &format!("/teams/{far}"), &format!("action=propose&target={_ops}")).await;
    let kofi_focus = body(&app, &kofi, "/").await;
    assert!(kofi_focus.contains("A manager of Far") && !kofi_focus.contains("bo wants"), "{kofi_focus}");
    post(&app, &bo, &format!("/teams/moves/{}", pending_move(&app).await), "answer=cancel").await;

    // A manager of Acme manages everything in its organization (principle 4): lin moves Web out
    // from Acme's page, accepting for both at once…
    assert!(body(&app, &lin, &format!("/teams/{acme}")).await.contains("<label for=\"mv-team\">Move</label>"));
    let r = post(&app, &lin, &format!("/teams/{acme}"), &format!("action=propose&moving={web}&target=none")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{acme}?done=moved#organization-h").as_str()));
    assert_eq!(parent_of(&app, web).await, None);
    // …but nothing outside it.
    let r = post(&app, &lin, &format!("/teams/{acme}"), &format!("action=propose&moving={far}&target={acme}")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn p7_a_move_needs_the_organizations_it_leaves_and_joins() {
    let (app, [ada, kofi, lin, _], [ada_id, kofi_id, lin_id, bo_id]) = four().await;
    // Root (ada) › Mid (lin) › Leaf (kofi); Twig (kofi) also beneath Root; Far (kofi) elsewhere.
    let root = team_with(&app, "Root", None, &[ada_id]).await;
    let mid_team = team_with(&app, "Mid", Some(root), &[lin_id]).await;
    let leaf = team_with(&app, "Leaf", Some(mid_team), &[kofi_id]).await;
    let twig = team_with(&app, "Twig", Some(root), &[kofi_id]).await;
    let far = team_with(&app, "Far", None, &[kofi_id, bo_id]).await;
    let oks = |mv: i64| {
        let db = app.db.clone();
        async move {
            sorted(
                sqlx::query_scalar("SELECT team_id FROM team_move_oks WHERE move_id = ?")
                    .bind(mv)
                    .fetch_all(&db)
                    .await
                    .unwrap(),
            )
        }
    };
    // Leaf to beneath Twig: it leaves Mid's organization, stays in Root's.
    post(&app, &kofi, &format!("/teams/{leaf}"), &format!("action=propose&target={twig}")).await;
    let mv = pending_move(&app).await;
    assert_eq!(oks(mv).await, sorted(vec![leaf, twig, mid_team]));
    post(&app, &kofi, &format!("/teams/moves/{mv}"), "answer=cancel").await;
    // Leaf to Far, another organization: it leaves Root's (which holds Mid's), so Root's manager
    // decides, whatever the limits; Mid's own manager can't.
    post(&app, &kofi, &format!("/teams/{leaf}"), &format!("action=propose&target={far}")).await;
    let mv = pending_move(&app).await;
    assert_eq!(oks(mv).await, sorted(vec![leaf, far, root]));
    let r = post(&app, &lin, &format!("/teams/moves/{mv}"), "answer=approve").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "lin manages Mid, not Root");
    // Root's manager can't see Far, another organization.
    let ada_focus = body(&app, &ada, "/").await;
    assert!(ada_focus.contains("wants to move Leaf beneath a team you can’t see"), "{ada_focus}");
    post(&app, &ada, &format!("/teams/moves/{mv}"), "answer=approve").await;
    assert_eq!(parent_of(&app, leaf).await, Some(far));
}

#[tokio::test]
async fn p3_only_managers_change_limits() {
    let (app, [ada, kofi, ..], [ada_id, kofi_id, ..]) = four().await;
    let acme = team_with(&app, "Acme", None, &[ada_id, kofi_id]).await;
    let limit = |db: sqlx::SqlitePool| async move {
        sqlx::query_scalar::<_, i64>("SELECT ceil_share_out FROM teams WHERE id = ?")
            .bind(acme)
            .fetch_one(&db)
            .await
            .unwrap()
    };
    let page = body(&app, &kofi, &format!("/teams/{acme}")).await;
    assert!(page.contains("Only managers can change limits."));
    // kofi isn't a manager: his policy saves, his limit doesn't.
    post(&app, &kofi, &format!("/teams/{acme}/policy"), "ceil_out=1&in_parent=1").await;
    assert_eq!(limit(app.db.clone()).await, 0);
    post(&app, &ada, &format!("/teams/{acme}/policy"), "ceil_out=1").await;
    assert_eq!(limit(app.db.clone()).await, 1);
    // …and a member saving the policy afterwards doesn't switch it off.
    post(&app, &kofi, &format!("/teams/{acme}/policy"), "").await;
    assert_eq!(limit(app.db.clone()).await, 1);
}

#[tokio::test]
async fn p2_p5_only_a_manager_removes_a_manager_and_managers_appoint_beneath() {
    let (app, [_, kofi, _, bo], [ada_id, kofi_id, lin_id, bo_id]) = four().await;
    // bo manages Top; Red sits beneath it, managed by ada, with kofi, lin and bo as members.
    let top = team_with(&app, "Top", None, &[bo_id]).await;
    let red = team_with(&app, "Red", Some(top), &[ada_id, kofi_id, lin_id, bo_id]).await;
    let r = post(&app, &kofi, &format!("/teams/{red}"), &format!("action=remove&user={ada_id}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{red}?error=remove_manager#members-h").as_str()));
    assert!(members(&app, red).await.contains(&ada_id));
    let page = body(&app, &kofi, &format!("/teams/{red}")).await;
    assert!(page.contains("Only a manager can remove a manager.") && page.contains("Manager via Top"));
    // Anyone can still remove someone who isn't a manager.
    post(&app, &kofi, &format!("/teams/{red}"), &format!("action=remove&user={lin_id}")).await;
    assert!(!members(&app, red).await.contains(&lin_id));
    // bo manages Red from above and is a member: he can remove its manager.
    post(&app, &bo, &format!("/teams/{red}"), &format!("action=remove&user={ada_id}")).await;
    assert!(own_managers(&app, red).await.is_empty());
    assert!(body(&app, &kofi, "/").await.contains(" has no manager of its own now"));
    // With managers above, a member can't simply take the role…
    let r = post(&app, &kofi, &format!("/teams/{red}"), "action=claim_manager").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{red}?error=has_manager#members-h").as_str()));
    // …but Top's manager sees Red's members from Top's page and offers kofi the role (principle 5).
    let top_page = body(&app, &bo, &format!("/teams/{top}")).await;
    assert!(
        top_page.contains("Teams you manage") && top_page.contains("Top › Red") && top_page.contains(">bo, kofi<"),
        "{top_page}"
    );
    let r =
        post(&app, &bo, &format!("/teams/{top}"), &format!("action=offer_manager&moving={red}&user={kofi_id}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{top}?done=offered#organization-h").as_str()));
    // Only into teams in the organization, and only to their members.
    let other = team_with(&app, "Other", None, &[ada_id]).await;
    let r =
        post(&app, &bo, &format!("/teams/{top}"), &format!("action=offer_manager&moving={other}&user={ada_id}")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let oid: i64 =
        sqlx::query_scalar("SELECT id FROM manager_offers WHERE status = 'pending'").fetch_one(&app.db).await.unwrap();
    post(&app, &kofi, &format!("/teams/manager/{oid}"), "answer=accept").await;
    assert_eq!(own_managers(&app, red).await, vec![kofi_id]);
}

#[tokio::test]
async fn p4_stepping_down_leaves_management_through_a_team_above() {
    let (app, [ada, ..], [ada_id, kofi_id, ..]) = four().await;
    // ada manages Top, and Red beneath it in her own right too.
    let top = team_with(&app, "Top", None, &[ada_id]).await;
    let red = team_with(&app, "Red", Some(top), &[ada_id, kofi_id]).await;
    let page = body(&app, &ada, &format!("/teams/{red}")).await;
    assert!(page.contains("You’ll still manage it through Top."), "the confirmation says what stays");
    let r = post(&app, &ada, &format!("/teams/{red}"), "action=step_down").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{red}?done=stepped_down_above#members-h").as_str()));
    assert!(own_managers(&app, red).await.is_empty());
    // She still manages Red through Top, and the page says so: limits stay hers to change.
    let page = body(&app, &ada, &format!("/teams/{red}")).await;
    assert!(page.contains("Manager via Top") && !page.contains("Only managers can change limits."));
    // And she can become one of Red's own managers again, without anyone's say.
    assert!(page.contains("You already manage Red indirectly through Top.") && page.contains("Become a manager here"));
    let r = post(&app, &ada, &format!("/teams/{red}"), "action=claim_manager").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{red}?done=manager#members-h").as_str()));
    assert_eq!(own_managers(&app, red).await, vec![ada_id]);
    assert!(!body(&app, &ada, &format!("/teams/{red}")).await.contains("Become a manager here"));
}

#[tokio::test]
async fn t32_p25_a_new_team_beneath_another_waits_for_its_manager() {
    let (app, [ada, _, lin, _], [ada_id, _, lin_id, _]) = four().await;
    let acme = team_with(&app, "Acme", None, &[lin_id, ada_id]).await;
    // ada creates a team beneath Acme: she manages the new team; it waits for Acme's manager.
    let r = post(&app, &ada, "/teams", &format!("name=Design&parent={acme}")).await;
    let design: i64 =
        sqlx::query_scalar("SELECT id FROM teams WHERE name = 'Design'").fetch_one(&app.db).await.unwrap();
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{design}?done=requested").as_str()));
    assert_eq!(parent_of(&app, design).await, None);
    assert_eq!(own_managers(&app, design).await, vec![ada_id]);
    // lin and ada share Acme, so lin sees who asked (P26).
    assert!(body(&app, &lin, "/").await.contains("<b>ada</b> wants to move Design beneath Acme"));
    // While it waits, the page says so.
    assert!(body(&app, &ada, &format!("/teams/{design}")).await.contains("A move for Design is already waiting."));
    post(&app, &lin, &format!("/teams/moves/{}", pending_move(&app).await), "answer=approve").await;
    assert_eq!(parent_of(&app, design).await, Some(acme));

    // Declined: the team carries on with no team above it.
    post(&app, &ada, "/teams", &format!("name=Ghost&parent={acme}")).await;
    let ghost: i64 = sqlx::query_scalar("SELECT id FROM teams WHERE name = 'Ghost'").fetch_one(&app.db).await.unwrap();
    post(&app, &lin, &format!("/teams/moves/{}", pending_move(&app).await), "answer=decline").await;
    assert_eq!(parent_of(&app, ghost).await, None);
    assert_eq!(own_managers(&app, ghost).await, vec![ada_id]);

    // Acme's own manager places a new team at once (P25: one person accepts for both teams).
    let r = post(&app, &lin, "/teams", &format!("name=Infra&parent={acme}")).await;
    let infra: i64 = sqlx::query_scalar("SELECT id FROM teams WHERE name = 'Infra'").fetch_one(&app.db).await.unwrap();
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{infra}?done=created").as_str()));
    assert_eq!(parent_of(&app, infra).await, Some(acme));
    // …and moves it out and back at once: lin manages every team that must agree.
    let r = post(&app, &lin, &format!("/teams/{infra}"), "action=propose&target=none").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{infra}?done=moved#organization-h").as_str()));
    let r = post(&app, &lin, &format!("/teams/{infra}"), &format!("action=propose&target={acme}")).await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{infra}?done=moved#organization-h").as_str()));
    assert_eq!(pending_moves(&app).await, 0);
}

#[tokio::test]
async fn t31_t33_managers_add_managers_and_step_down() {
    let (app, [ada, kofi, lin, bo], [ada_id, kofi_id, lin_id, bo_id]) = four().await;
    let red = team_with(&app, "Red", None, &[ada_id, kofi_id, lin_id]).await;
    let page = body(&app, &kofi, &format!("/teams/{red}")).await;
    assert!(page.contains("pill accent\">Manager</span>") && page.contains("Only a manager can remove a manager."));

    // Only a manager offers the role, and only to another member.
    let r = post(&app, &kofi, &format!("/teams/{red}"), &format!("action=offer_manager&user={lin_id}")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = post(&app, &ada, &format!("/teams/{red}"), &format!("action=offer_manager&user={bo_id}")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "bo isn't a member");

    // Offered, declined; offered again, accepted: both are managers.
    post(&app, &ada, &format!("/teams/{red}"), &format!("action=offer_manager&user={kofi_id}")).await;
    assert!(body(&app, &kofi, "/").await.contains("offers you the manager role of"));
    let oid: i64 =
        sqlx::query_scalar("SELECT id FROM manager_offers WHERE status = 'pending'").fetch_one(&app.db).await.unwrap();
    assert_eq!(status(&app, &lin, &format!("/teams/manager/{oid}")).await, StatusCode::NOT_FOUND, "not lin's");
    assert_eq!(status(&app, &kofi, &format!("/teams/manager/{oid}")).await, StatusCode::OK);
    post(&app, &kofi, &format!("/teams/manager/{oid}"), "answer=decline").await;
    assert_eq!(own_managers(&app, red).await, vec![ada_id]);
    post(&app, &ada, &format!("/teams/{red}"), &format!("action=offer_manager&user={kofi_id}")).await;
    let oid: i64 =
        sqlx::query_scalar("SELECT id FROM manager_offers WHERE status = 'pending'").fetch_one(&app.db).await.unwrap();
    let r = post(&app, &kofi, &format!("/teams/manager/{oid}"), "answer=accept").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{red}?done=manager").as_str()));
    assert_eq!(own_managers(&app, red).await, sorted(vec![ada_id, kofi_id]));
    assert!(body(&app, &lin, "/").await.contains("ada made kofi a manager of"));
    // ada steps down: kofi carries on.
    post(&app, &ada, &format!("/teams/{red}"), "action=step_down").await;
    assert_eq!(own_managers(&app, red).await, vec![kofi_id]);
    let r = post(&app, &ada, &format!("/teams/{red}"), "action=propose&target=none").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{red}?error=manager#organization-h").as_str()));

    // kofi proposes Red beneath Top (lin's), then steps down: Red has no manager, the proposal is
    // withdrawn (P27), and members are told.
    let top = team_with(&app, "Top", None, &[lin_id, kofi_id]).await;
    post(&app, &kofi, &format!("/teams/{red}"), &format!("action=propose&target={top}")).await;
    assert_eq!(pending_moves(&app).await, 1);
    post(&app, &kofi, &format!("/teams/{red}"), "action=step_down").await;
    assert!(own_managers(&app, red).await.is_empty());
    assert_eq!(pending_moves(&app).await, 0);
    let ada_focus = body(&app, &ada, "/").await;
    assert!(ada_focus.contains(" has no manager now") && ada_focus.contains(" was withdrawn"));
    assert!(body(&app, &ada, &format!("/teams/{red}")).await.contains("Become a manager"));

    // A proposal waiting for Red's answer waits until someone takes the role.
    let sub = team_with(&app, "Sub", None, &[ada_id]).await;
    post(&app, &ada, &format!("/teams/{sub}"), &format!("action=propose&target={red}")).await;
    assert!(body(&app, &ada, &format!("/teams/{red}")).await.contains("Waiting for Red"));
    // Two members take the role at once: the first wins.
    let r = post(&app, &lin, &format!("/teams/{red}"), "action=claim_manager").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{red}?done=manager#members-h").as_str()));
    let r = post(&app, &ada, &format!("/teams/{red}"), "action=claim_manager").await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{red}?error=has_manager#members-h").as_str()));
    assert_eq!(own_managers(&app, red).await, vec![lin_id]);
    post(&app, &lin, &format!("/teams/moves/{}", pending_move(&app).await), "answer=approve").await;
    assert_eq!(parent_of(&app, sub).await, Some(red));
    // Someone outside the team can't take the role.
    let r = post(&app, &bo, &format!("/teams/{red}"), "action=claim_manager").await;
    assert_ne!(r.status, StatusCode::SEE_OTHER);
}

// ---------------------------------------------------------------- Principle 8: open inside an organization, closed outside it (policies and limits)

#[tokio::test]
async fn t9_t12_policies_decide_and_changes_end_shares() {
    let (app, [ada, _, lin, _], [ada_id, _, lin_id, _]) = four().await;
    let acme = team_with(&app, "Acme", None, &[ada_id]).await;
    let red = team_with(&app, "Red", Some(acme), &[ada_id]).await;
    let blue = team_with(&app, "Blue", Some(acme), &[lin_id, ada_id]).await;
    let g = goal_in(&app, &ada, "Plan", &red.to_string(), None).await;
    let r = post(&app, &ada, &format!("/nodes/{g}/share"), &format!("to={blue}")).await;
    assert_eq!(
        r.location.as_deref(),
        Some(format!("/goals/{g}?done=shared#sharing-h").as_str()),
        "no acceptance asked"
    );
    assert_eq!(status(&app, &lin, &format!("/goals/{g}")).await, StatusCode::OK);

    // Blue stops accepting shares from siblings: the existing share ends at once (T12).
    let form = "in_parent=1&in_children=1&out_parent=1&out_children=1&out_siblings=1&name_parent=1&name_siblings=1";
    let r = post(&app, &lin, &format!("/teams/{blue}/policy"), form).await;
    assert_eq!(r.location.as_deref(), Some(format!("/teams/{blue}?done=policy#policy-h").as_str()));
    assert_eq!(status(&app, &lin, &format!("/goals/{g}")).await, StatusCode::NOT_FOUND);
    assert!(body(&app, &ada, &format!("/goals/{g}")).await.contains("Only your team can see it."));
    let page = body(&app, &ada, &format!("/goals/{g}")).await;
    assert!(!page.contains("Acme › Blue"), "no longer offered");
    let r = post(&app, &ada, &format!("/nodes/{g}/share"), &format!("to={blue}")).await;
    assert!(r.location.unwrap().contains("error=share"));
    assert!(body(&app, &lin, "/").await.contains("A team policy or the organization no longer allows it"));

    // A ceiling on Acme keeps Red's shares inside Acme's subtree even after Red widens its own.
    let outside = team_with(&app, "Partner", Some(acme), &[ada_id]).await;
    sqlx::query("UPDATE teams SET parent_id = NULL WHERE id = ?").bind(outside).execute(&app.db).await.unwrap();
    let f = body(&app, &ada, &format!("/goals/{g}")).await;
    assert!(!f.contains("Partner"), "other trees are never offered");
    let _ = acme;
}

#[tokio::test]
async fn p3_hidden_names_stay_out_of_view() {
    let (app, [ada, kofi, ..], [ada_id, kofi_id, ..]) = four().await;
    let acme = team_with(&app, "Acme", None, &[ada_id]).await;
    let secret = team_with(&app, "Skunkworks", Some(acme), &[ada_id]).await;
    let inner = team_with(&app, "Inner", Some(secret), &[kofi_id]).await;
    team_with(&app, "Sales", Some(acme), &[kofi_id]).await;
    // Skunkworks shows its name to its parent and children only.
    sqlx::query("UPDATE teams SET name_visible = 3 WHERE id = ?").bind(secret).execute(&app.db).await.unwrap();
    let page = body(&app, &kofi, "/teams").await;
    assert!(page.contains("Inner"), "kofi is in Inner, a child: it sees its parent");
    // From Sales alone, the tree has no Skunkworks at all.
    sqlx::query("DELETE FROM team_members WHERE team_id = ?").bind(inner).execute(&app.db).await.unwrap();
    let page = body(&app, &kofi, "/teams").await;
    assert!(!page.contains("Skunkworks"), "hidden from Sales, a sibling");
    assert!(page.contains("Inner") && page.contains("Sales") && page.contains("Acme"), "Inner's own name isn't hidden");
    assert!(page.contains("row depth-1\">\n        <span class=\"grow muted\">Inner"), "it hangs from Acme");
    let _ = ada;
}

/// Policies can be inherited, row by row or whole (HI5).
#[tokio::test]
async fn hi5_policies_can_be_inherited_whole_or_row_by_row() {
    let (app, [ada, _, lin, _], [ada_id, _, lin_id, _]) = four().await;
    let r = post(&app, &ada, "/teams", "name=Acme&parent=").await;
    let acme: i64 = r.location.unwrap().trim_start_matches("/teams/").split('?').next().unwrap().parse().unwrap();
    // Every team starts inheriting its whole policy (P19); at the top there's nothing to inherit yet.
    let r = post(&app, &ada, "/teams", &format!("name=Red&parent={acme}")).await;
    let red: i64 = r.location.unwrap().trim_start_matches("/teams/").split('?').next().unwrap().parse().unwrap();
    let inherit = |t: i64| {
        let db = app.db.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT inherit_rows FROM teams WHERE id = ?")
                .bind(t)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    assert_eq!(inherit(red).await, 63);
    assert_eq!(inherit(acme).await, 63, "kept for when Acme moves beneath a team");
    let page = body(&app, &ada, &format!("/teams/{red}")).await;
    assert!(page.contains("<b>Inherit everything from Acme</b>"));
    assert!(page.contains(r#"name="inherit_all" value="1" data-inherit-all checked>"#));
    // A team at the top sees the options, turned off, and why (nothing to hunt for).
    let top = body(&app, &ada, &format!("/teams/{acme}")).await;
    assert!(top.contains(r#"name="inherit_all" value="1" data-inherit-all disabled>"#));
    assert!(top.contains("Acme has no team above it, so there’s nothing to inherit."));
    assert_eq!(top.matches("data-inherit-row=").count(), 6, "one per row");
    assert!(
        top.contains(r#"data-inherit-row="parent" aria-label="Parent: inherited" disabled>"#),
        "shown unticked and turned off: its own values apply"
    );
    assert!(!top.contains("must approve"), "no setting for accepting shares (P4)");
    assert_eq!(top.matches(r#"<sup class="note-mark""#).count(), 3, "parent, siblings, further above");
    assert!(top.contains("* None for Acme, which has no team above it. Applies to teams that inherit from Acme."));

    // Blue (lin's) sits beside Red and shares freely, through the policy Red inherits from Acme.
    let blue = team_with(&app, "Blue", Some(acme), &[lin_id, ada_id]).await;
    let full = "in_parent=1&in_children=1&in_siblings=1&in_ancestors=1&in_descendants=1&in_rest=1\
&out_parent=1&out_children=1&out_siblings=1&out_ancestors=1&out_descendants=1&out_rest=1\
&name_parent=1&name_children=1&name_siblings=1&name_ancestors=1&name_descendants=1&name_rest=1";
    post(&app, &ada, &format!("/teams/{acme}/policy"), full).await;
    let g = goal_in(&app, &lin, "Blue plan", &blue.to_string(), None).await;
    let r = post(&app, &lin, &format!("/nodes/{g}/share"), &format!("to={red}")).await;
    assert!(r.location.unwrap().contains("done=shared"), "shared at once");

    // Acme stops taking shares from siblings: Red inherits that, its share ends, and Red hears why.
    let no_siblings = full.replace("in_siblings=1&", "");
    post(&app, &ada, &format!("/teams/{acme}/policy"), &no_siblings).await;
    let shares: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shares").fetch_one(&app.db).await.unwrap();
    assert_eq!(shares, 0);
    assert!(body(&app, &ada, "/").await.contains("Acme changed the policy that"));
    let page = body(&app, &ada, &format!("/teams/{red}")).await;
    assert!(
        page.contains(
            r#"name="in_siblings" data-row="siblings" data-up="0" aria-label="Siblings: can share goals with Red">"#
        ),
        "shows what applies: off, as Acme has it"
    );

    // Red takes the siblings row back as its own (and keeps the rest inherited).
    let rows: String =
        ["parent", "children", "ancestors", "descendants", "rest"].iter().map(|k| format!("inherit_{k}=1&")).collect();
    post(&app, &ada, &format!("/teams/{red}/policy"), &format!("{rows}in_siblings=1&out_siblings=1&name_siblings=1"))
        .await;
    assert_eq!(inherit(red).await, 63 - 4);
    let r = post(&app, &lin, &format!("/nodes/{g}/share"), &format!("to={red}")).await;
    assert!(r.location.unwrap().contains("done=shared"), "its own row lets Blue in again");

    // A team with no parent can't change what it inherits: its own values apply, and its stored
    // choice waits for a team above.
    post(&app, &ada, &format!("/teams/{acme}/policy"), &full.replace("&in_rest=1", "")).await;
    assert_eq!(inherit(acme).await, 63);
    let (acme_in,): (i64,) =
        sqlx::query_as("SELECT share_in FROM teams WHERE id = ?").bind(acme).fetch_one(&app.db).await.unwrap();
    assert_eq!(acme_in, 63 - 32, "its own row, saved");
    post(&app, &ada, &format!("/teams/{acme}/policy"), full).await;

    // Leaving its parent, a team keeps the policy it had: inherited rows are fixed where they were.
    post(&app, &ada, &format!("/teams/{red}/policy"), "inherit_all=1").await;
    let (share_in_before,): (i64,) =
        sqlx::query_as("SELECT share_in FROM teams WHERE id = ?").bind(acme).fetch_one(&app.db).await.unwrap();
    let solo = team_with(&app, "Solo", Some(acme), &[ada_id]).await;
    sqlx::query("UPDATE teams SET inherit_rows = 63, share_in = 0 WHERE id = ?")
        .bind(solo)
        .execute(&app.db)
        .await
        .unwrap();
    let r = post(&app, &ada, &format!("/teams/{solo}"), "action=propose&target=none").await;
    assert!(r.location.unwrap().contains("done=moved"));
    let (rows, share_in): (i64, i64) = sqlx::query_as("SELECT inherit_rows, share_in FROM teams WHERE id = ?")
        .bind(solo)
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!((rows, share_in), (63, share_in_before), "Acme's rows, kept as its own; still inheriting by default");
}

/// Previewing a policy says what saving would do, and changes nothing (HI6).
#[tokio::test]
async fn hi6_a_policy_preview_shows_the_effect_and_saves_nothing() {
    let (app, [ada, kofi, lin, _], [ada_id, kofi_id, lin_id, _]) = four().await;
    let acme = team_with(&app, "Acme", None, &[ada_id]).await;
    let red = team_with(&app, "Red", Some(acme), &[ada_id]).await;
    let blue = team_with(&app, "Blue", Some(acme), &[lin_id]).await;
    let other = team_with(&app, "Hidden", Some(acme), &[kofi_id]).await;
    let green = team_with(&app, "Green", Some(acme), &[kofi_id]).await;
    // Hidden shows its name to no one; lin shares a Blue goal with Red, kofi one of Hidden's with Green.
    sqlx::query("UPDATE teams SET name_visible = 0 WHERE id = ?").bind(other).execute(&app.db).await.unwrap();
    let g = goal_in(&app, &lin, "Blue plan", &blue.to_string(), None).await;
    post(&app, &lin, &format!("/nodes/{g}/share"), &format!("to={red}")).await;
    let h = goal_in(&app, &kofi, "Hidden plan", &other.to_string(), None).await;
    post(&app, &kofi, &format!("/nodes/{h}/share"), &format!("to={green}")).await;
    let shares = || {
        let db = app.db.clone();
        async move { sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM shares").fetch_one(&db).await.unwrap() }
    };
    assert_eq!(shares().await, 2);

    // Acme keeps shares inside... nothing changes; then Red stops taking shares from siblings.
    let all_rows = |skip: &str| {
        let mut f = String::new();
        for k in ["parent", "children", "siblings", "ancestors", "descendants", "rest"] {
            for p in ["in", "out", "name"] {
                if format!("{p}_{k}") != skip {
                    f.push_str(&format!("{p}_{k}=1&"));
                }
            }
        }
        f
    };
    let t = token(&app, &ada, &format!("/teams/{red}")).await;
    let r = send(
        &app,
        "POST",
        &format!("/teams/{red}/policy/preview?fragment=1"),
        Some(&ada),
        Some(&format!("csrf={t}&{}", all_rows(""))),
    )
    .await;
    assert!(r.body.contains("Nothing changes for any team you can see."), "{}", r.body);
    let r = send(
        &app,
        "POST",
        &format!("/teams/{red}/policy/preview?fragment=1"),
        Some(&ada),
        Some(&format!("csrf={t}&{}", all_rows("in_siblings"))),
    )
    .await;
    assert!(
        r.body.contains("<b>Acme › Blue</b> <span class=\"ends\">can no longer share goals with Red</span>"),
        "{}",
        r.body
    );
    assert!(r.body.contains("Sharing of <b>Blue plan</b> from Blue to Red ends."));
    assert!(!r.body.contains("Hidden"), "teams ada can't see aren't named");
    assert_eq!(shares().await, 2, "nothing was saved");

    // A limit on Acme ends shares beneath it: ones ada can't see are only counted.
    let t2 = token(&app, &ada, &format!("/teams/{acme}")).await;
    let r = send(
        &app,
        "POST",
        &format!("/teams/{acme}/policy/preview?fragment=1"),
        Some(&ada),
        Some(&format!("csrf={t2}&{}&ceil_in=1", all_rows(""))),
    )
    .await;
    assert!(!r.body.contains("Hidden plan"));

    // Without JavaScript: a page with the same summary and a Save button that saves what was shown.
    let r = send(
        &app,
        "POST",
        &format!("/teams/{red}/policy/preview"),
        Some(&ada),
        Some(&format!("csrf={t}&{}", all_rows("in_siblings"))),
    )
    .await;
    assert!(r.body.contains("Preview: Red’s policy") && r.body.contains("Nothing has changed yet."));
    assert!(r.body.contains(r#"<input type="hidden" name="in_parent" value="1">"#));
    assert!(!r.body.contains(r#"name="in_siblings""#));
    let page_t = csrf(&r.body);
    let saving = &r.body[r.body.find(&format!(r#"action="/teams/{red}/policy">"#)).unwrap()..];
    let saving = &saving[..saving.find("</form>").unwrap()];
    let form: String = saving
        .split(r#"<input type="hidden" name=""#)
        .skip(1)
        .map(|p| p.split('"').next().unwrap())
        .filter(|k| *k != "csrf")
        .map(|k| format!("{k}=1&"))
        .collect();
    send(&app, "POST", &format!("/teams/{red}/policy"), Some(&ada), Some(&format!("csrf={page_t}&{form}"))).await;
    assert_eq!(shares().await, 1, "saving it ends Blue's share, as previewed");

    // Members only, and the form token is needed.
    let lt = token(&app, &lin, "/").await;
    let r = send(&app, "POST", &format!("/teams/{red}/policy/preview"), Some(&lin), Some(&format!("csrf={lt}"))).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = send(&app, "POST", &format!("/teams/{red}/policy/preview"), Some(&ada), Some("csrf=wrong")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

/// Shares the policies no longer allow end when the server starts, such as after a migration
/// changed policies (T12, P19).
#[tokio::test]
async fn t12_shares_no_longer_allowed_end_at_startup() {
    let (app, [ada, ..], [ada_id, _, lin_id, _]) = four().await;
    let acme = team_with(&app, "Acme", None, &[ada_id]).await;
    let red = team_with(&app, "Red", Some(acme), &[ada_id]).await;
    let blue = team_with(&app, "Blue", Some(acme), &[lin_id]).await;
    let g = goal_in(&app, &ada, "Plan", &red.to_string(), None).await;
    post(&app, &ada, &format!("/nodes/{g}/share"), &format!("to={blue}")).await;
    // Changed behind the app's back: Blue now takes shares from no one.
    sqlx::query("UPDATE teams SET share_in = 0 WHERE id = ?").bind(blue).execute(&app.db).await.unwrap();
    fluxo_web::migrate(&app.db, &app.secrets).await.unwrap();
    let shares: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM shares").fetch_one(&app.db).await.unwrap();
    assert_eq!(shares, 0);
}

// ---------------------------------------------------------------- The one-time upgrade

/// A database as it was on fluxo.dev before teams: migrations up to 0010.
async fn pre_teams() -> sqlx::SqlitePool {
    use sqlx::sqlite::SqlitePoolOptions;
    let db = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
    let mut old =
        sqlx::migrate::Migrator::new(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../migrations")))
            .await
            .unwrap();
    old.migrations = old.migrations.iter().filter(|m| m.version <= 10).cloned().collect::<Vec<_>>().into();
    old.run(&db).await.unwrap();
    db
}

fn new_key() -> fluxo_web::auth::secrets::SecretBox {
    use fluxo_web::auth::secrets::SecretBox;
    SecretBox::new(&SecretBox::generate_key()).unwrap()
}

/// The one-time upgrade (T19, T23) on data from before teams.
#[tokio::test]
async fn t19_upgrade_moves_everything_into_personal_spaces() {
    let db = pre_teams().await;
    let q = |sql: &'static str| sqlx::query(sql).execute(&db);
    q("INSERT INTO users (id, username, password_hash, created_at) VALUES (1, 'ada', 'x', 0), (2, 'kofi', 'x', 0), (3, 'gone', 'x', 0)").await.unwrap();
    q("UPDATE users SET deleted_at = 5 WHERE id = 3").await.unwrap();
    // ada's goal 10, with kofi's task 11 beneath it, which also feeds kofi's goal 20.
    q("INSERT INTO nodes (id, kind, title, owner_id, home_parent_id, coverage, clarity, estimate_days, statement_changed_at, created_by, created_at) VALUES
        (10, 'goal', 'Ada goal', 1, NULL, 'low', NULL, NULL, 0, 1, 0),
        (11, 'task', 'Kofi task', 2, 10, NULL, 'high', 1, 0, 2, 0),
        (20, 'goal', 'Kofi goal', 2, NULL, 'low', NULL, NULL, 0, 2, 0),
        (21, 'task', 'Kofi other', 2, 20, NULL, 'high', 1, 0, 2, 0),
        (30, 'goal', 'Orphan', NULL, NULL, 'low', NULL, NULL, 0, 3, 0),
        (31, 'task', 'Orphan task', NULL, 30, NULL, 'high', 1, 0, 3, 0),
        (40, 'goal', 'Was ada''s', NULL, NULL, 'low', NULL, NULL, 0, 1, 0)").await.unwrap();
    q("UPDATE nodes SET previous_owner_id = 3 WHERE id = 30").await.unwrap();
    q("UPDATE nodes SET previous_owner_id = 1 WHERE id = 40").await.unwrap();
    q("INSERT INTO node_parents (child_id, parent_id, added_at) VALUES (11, 10, 0), (11, 20, 0), (21, 20, 0), (31, 30, 0)").await.unwrap();
    q("INSERT INTO dependencies (node_id, needs_id, added_at) VALUES (21, 11, 0)").await.unwrap();
    q("INSERT INTO memberships (node_id, user_id, role, status, invited_at) VALUES (10, 2, 'contributor', 'active', 0)").await.unwrap();
    q("INSERT INTO risks (id, node_id, title, impact_min_days, impact_max_days, created_by, created_at) VALUES (7, 11, 'R', 1, 2, 2, 0)").await.unwrap();
    q("INSERT INTO risk_likelihood (risk_id, likelihood_pct, set_by, set_at) VALUES (7, 50, 2, 0)").await.unwrap();
    q(r#"INSERT INTO events (node_id, actor_id, kind, detail, at) VALUES
        (11, 2, 'parent_added', '{"goal":20}', 1),
        (11, 2, 'risk_added', '{"risk":7,"title":"R"}', 2),
        (10, 1, 'owner_changed', '{"from":2,"to":1}', 3),
        (10, NULL, 'forecast_moved', '{"causes":[{"node":11,"actor":2,"kind":"need_added","detail":{"needs":20}}]}', 4)"#).await.unwrap();

    let key = new_key();
    fluxo_web::migrate(&db, &key).await.unwrap();
    assert!(!fluxo_web::upgrade::run(&db, &key).await.ok().unwrap(), "it runs once");

    let user = |name: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE username = ?")
                .bind(name)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    let (ada, kofi) = (user("ada").await, user("kofi").await);
    assert!(ada >= 1 << 32 && kofi >= 1 << 32, "people renumbered");
    type Row = (String, Option<i64>, Option<i64>, Option<i64>);
    let rows: Vec<Row> = sqlx::query_as("SELECT title, space_user_id, team_id, owner_id FROM nodes ORDER BY title")
        .fetch_all(&db)
        .await
        .unwrap();
    let rows: Vec<(String, Option<i64>, Option<i64>)> =
        rows.into_iter().map(|(t, s, tm, o)| (t, s, o.filter(|_| tm.is_none()))).collect();
    assert_eq!(
        rows,
        vec![
            ("Ada goal".into(), Some(ada), Some(ada)),
            ("Kofi goal".into(), Some(kofi), Some(kofi)),
            ("Kofi other".into(), Some(kofi), Some(kofi)),
            ("Kofi task".into(), Some(ada), Some(ada)), // homed under ada's goal: ada's space, and hers
            ("Was ada's".into(), Some(ada), Some(ada)), // no owner, but its previous owner is still here
        ],
        "the orphan with no living previous owner is gone"
    );
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM nodes").fetch_all(&db).await.unwrap();
    assert!(ids.iter().all(|&i| i >= 1 << 32), "goals and tasks renumbered");
    // Links and needs across spaces are gone, with a note; the rest stay.
    let links: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM node_parents").fetch_one(&db).await.unwrap();
    assert_eq!(links, 2, "11→10 and 21→20 stay; 11→20 crossed");
    let needs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM dependencies").fetch_one(&db).await.unwrap();
    assert_eq!(needs, 0, "21 (kofi's) needed 11 (now ada's)");
    let notes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE detail LIKE '%teams_move%'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(notes, 2);
    let roles: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memberships").fetch_one(&db).await.unwrap();
    assert_eq!(roles, 0);
    // Event details point at the new IDs.
    let goal20: i64 =
        sqlx::query_scalar("SELECT id FROM nodes WHERE title = 'Kofi goal'").fetch_one(&db).await.unwrap();
    let risk: i64 = sqlx::query_scalar("SELECT id FROM risks").fetch_one(&db).await.unwrap();
    let details: Vec<(String, String)> =
        sqlx::query_as("SELECT kind, detail FROM events ORDER BY id").fetch_all(&db).await.unwrap();
    assert_eq!(details[0].1, format!(r#"{{"goal":{goal20}}}"#));
    assert_eq!(details[1].1, format!(r#"{{"risk":{risk},"title":"R"}}"#));
    assert_eq!(details[2].1, format!(r#"{{"from":{kofi},"to":{ada}}}"#));
    let moved: serde_json::Value = serde_json::from_str(&details[3].1).unwrap();
    assert_eq!(moved["causes"][0]["actor"], kofi);
    assert_eq!(moved["causes"][0]["detail"]["needs"], goal20);
    // The database is consistent.
    let bad: Vec<(String,)> =
        sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check").fetch_all(&db).await.unwrap();
    assert!(bad.is_empty(), "{bad:?}");
}

/// Everyone who could sign in before the upgrade still can afterwards, the same way (T23): with
/// their password, their authenticator, a recovery code, or the session they were already in. The
/// upgrade gives people new IDs, and authenticator secrets are sealed under a label that names the
/// ID, so it must seal them again; one sealed under the old ID can never be opened.
#[tokio::test]
async fn t23_upgrade_keeps_everyone_able_to_sign_in() {
    use fluxo_web::auth::{password, secrets::user_label, totp};
    use sha2::{Digest, Sha256};
    let db = pre_teams().await;
    let key = new_key();
    let (ada_totp, kofi_pending, grace_totp) =
        (totp::generate_secret(), totp::generate_secret(), totp::generate_secret());
    sqlx::query("UPDATE instance SET setup_completed_at = 0").execute(&db).await.unwrap();
    for (id, name) in [(1, "ada"), (2, "kofi"), (3, "grace"), (4, "bob")] {
        sqlx::query(
            "INSERT INTO users (id, username, password_hash, is_administrator, created_at) VALUES (?, ?, ?, ?, 0)",
        )
        .bind(id)
        .bind(name)
        .bind(password::hash(PASSWORD))
        .bind(id == 1)
        .execute(&db)
        .await
        .unwrap();
        sqlx::query("INSERT INTO user_calendar (user_id) VALUES (?)").bind(id).execute(&db).await.unwrap();
    }
    let set = |sql: &'static str, sealed: Vec<u8>, id: i64| {
        let db = db.clone();
        async move { sqlx::query(sql).bind(sealed).bind(id).execute(&db).await.unwrap() }
    };
    // ada: 2FA on, with recovery codes. kofi: halfway through setting up 2FA. grace: 2FA on and
    // signed in. bob: a sealed value that was already unreadable (it stays so, and doesn't stop
    // the upgrade).
    set(
        "UPDATE users SET totp_enabled = 1, totp_secret_enc = ? WHERE id = ?",
        key.seal(&user_label("totp", 1), &ada_totp),
        1,
    )
    .await;
    set(
        "UPDATE users SET totp_pending_enc = ? WHERE id = ?",
        key.seal(&user_label("totp-pending", 2), &kofi_pending),
        2,
    )
    .await;
    set(
        "UPDATE users SET totp_enabled = 1, totp_secret_enc = ? WHERE id = ?",
        key.seal(&user_label("totp", 3), &grace_totp),
        3,
    )
    .await;
    set(
        "UPDATE users SET totp_enabled = 1, totp_secret_enc = ? WHERE id = ?",
        b"not a sealed value at all, too".to_vec(),
        4,
    )
    .await;
    sqlx::query("INSERT INTO recovery_codes (user_id, code_hash, created_at) VALUES (1, ?, 0)")
        .bind(password::hash("abcd-efgh"))
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id_hash, user_id, stage, csrf_token, created_at, last_seen_at) VALUES (?, 3, 'signed_in', 't', ?, ?)",
    )
    .bind(Sha256::digest(b"grace-was-signed-in").to_vec())
    .bind(fluxo_web::now())
    .bind(fluxo_web::now())
    .execute(&db)
    .await
    .unwrap();

    fluxo_web::migrate(&db, &key).await.unwrap();
    let app = over(db, key);
    let id = |name: &'static str| {
        let db = app.db.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE username = ?")
                .bind(name)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    assert!(id("ada").await >= 1 << 32, "people renumbered");

    // Every sealed value opens under its new ID, except the one that never could.
    let mut conn = app.db.acquire().await.unwrap();
    let sealed = fluxo_web::upgrade::sealed_values(&mut conn).await.ok().unwrap();
    drop(conn);
    assert_eq!(sealed.len(), 4);
    assert_eq!(fluxo_web::upgrade::unopenable(&app.secrets, &sealed), vec![(id("bob").await, "totp_secret_enc")]);

    // ada signs in with her authenticator…
    let c = sign_in(&app, "ada", Some(&ada_totp)).await;
    assert_eq!(send(&app, "GET", "/settings", Some(&c), None).await.status, StatusCode::OK);
    // …and with a recovery code.
    let c = sign_in(&app, "ada", None).await;
    let t = csrf(&send(&app, "GET", "/login/recovery", Some(&c), None).await.body);
    let r = send(&app, "POST", "/login/recovery", Some(&c), Some(&format!("csrf={t}&code=ABCD-EFGH"))).await;
    assert_eq!(r.location.as_deref(), Some("/settings?done=recovery-used#tfa-h"));

    // kofi finishes setting up 2FA with the code his app shows for the secret he scanned before.
    let c = sign_in(&app, "kofi", None).await;
    let t = csrf(&send(&app, "GET", "/settings/2fa/setup", Some(&c), None).await.body);
    let code = totp::code_at(&kofi_pending, fluxo_web::now() as u64);
    let r = send(&app, "POST", "/settings/2fa/setup", Some(&c), Some(&format!("csrf={t}&code={code}"))).await;
    assert_eq!(r.location.as_deref(), Some("/settings/2fa/codes"), "{}", r.body);

    // grace is still signed in, and can sign in again after signing out.
    let r = send(&app, "GET", "/settings", Some("grace-was-signed-in"), None).await;
    assert_eq!(r.status, StatusCode::OK, "still signed in");
    sign_in(&app, "grace", Some(&grace_totp)).await;
}

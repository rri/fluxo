//! Statistics for Administrators (ST1–ST8): what's recorded, the catch-up, and the page.

mod common;
use common::*;

use axum::http::StatusCode;
use fluxo_web::stats::{self, hour_of};
use fluxo_web::{now, util};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

async fn scalar(app: &App, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&app.db).await.unwrap()
}

async fn exec(app: &App, sql: &str) {
    sqlx::query(sql).execute(&app.db).await.unwrap();
}

fn today() -> i64 {
    now().div_euclid(86_400)
}

/// "Dec 2, 2026", as the daily view's rows are labelled.
fn label(day: i64) -> String {
    let s = util::iso(day);
    let (y, m, d): (i64, usize, u32) = (s[0..4].parse().unwrap(), s[5..7].parse().unwrap(), s[8..10].parse().unwrap());
    format!("{} {d}, {y}", MONTHS[m - 1])
}

/// A table row of a chart (the tables are for screen readers): the period, then each series.
fn row(day: i64, cells: &[&str]) -> String {
    let cells: String = cells.iter().map(|c| format!("<td>{c}</td>")).collect();
    format!(r#"<tr><th scope="row">{}</th>{cells}</tr>"#, label(day))
}

/// The part of the page for one chart.
fn chart<'a>(body: &'a str, id: &str) -> &'a str {
    let start = body.find(&format!(r#"id="chart-{id}""#)).unwrap_or_else(|| panic!("no chart {id}"));
    let rest = &body[start..];
    &rest[..rest.find("</figure>").unwrap()]
}

#[tokio::test]
async fn st4_only_administrators_see_statistics() {
    let (app, _) = with_ada(false).await;
    add_user(&app, "kofi", false).await;
    let ada = sign_in(&app, "ada", None).await;
    let kofi = sign_in(&app, "kofi", None).await;

    assert_eq!(send(&app, "GET", "/admin/stats", None, None).await.location.as_deref(), Some("/login"));
    let r = send(&app, "GET", "/admin/stats", Some(&kofi), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "anyone else: as if there were nothing there");
    assert!(!send(&app, "GET", "/settings", Some(&kofi), None).await.body.contains("/admin/stats"), "no menu item");

    let settings = send(&app, "GET", "/settings", Some(&ada), None).await.body;
    assert!(settings.contains(r#"<a class="menu-item" href="/admin/stats">Statistics</a>"#), "in the menu");
    assert!(settings.find(">Settings</a>").unwrap() < settings.find(">Statistics</a>").unwrap(), "below Settings");
    let r = send(&app, "GET", "/admin/stats", Some(&ada), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.csp);
    assert!(r.body.contains("<h1>Statistics</h1>"));
    assert!(r.body.contains("<p class=\"sub\">Usage metrics for this instance.</p>"));
    assert!(r.body.contains(r#"href="/admin/stats?by=day&#38;tz=utc" aria-current="page">Daily</a>"#));
    assert!(r.body.contains(r#"href="/admin/stats?by=day&#38;tz=utc" aria-current="page">UTC</a>"#));
}

#[tokio::test]
async fn st1_an_hour_of_use_is_recorded_once_from_pages_and_the_api() {
    let (app, _) = with_ada(false).await;
    let kofi = add_user(&app, "kofi", false).await;
    let lin = add_user(&app, "lin", false).await;
    let hours = |u: i64| {
        let app = &app;
        async move {
            sqlx::query_scalar::<_, i64>("SELECT hour FROM activity_hours WHERE user_id = ?")
                .bind(u)
                .fetch_all(&app.db)
                .await
                .unwrap()
        }
    };
    assert!(hours(kofi).await.is_empty());
    let c = sign_in(&app, "kofi", None).await;
    for _ in 0..3 {
        send(&app, "GET", "/goals", Some(&c), None).await;
    }
    assert_eq!(hours(kofi).await, vec![hour_of(now())], "one row for the hour");
    let t = token_for(&app, lin, "profile:read").await;
    assert_eq!(api(&app, "GET", "/api/v1/profile", Some(&t), None).await.status, StatusCode::OK);
    assert_eq!(hours(lin).await, vec![hour_of(now())], "an app or script acting for them counts");
}

#[tokio::test]
async fn st1_deleting_an_account_deletes_its_activity() {
    let (app, _) = with_ada(false).await;
    let kofi = add_user(&app, "kofi", false).await;
    let c = sign_in(&app, "kofi", None).await;
    let t = csrf(&send(&app, "GET", "/settings/delete", Some(&c), None).await.body);
    assert_eq!(scalar(&app, &format!("SELECT COUNT(*) FROM activity_hours WHERE user_id = {kofi}")).await, 1);
    send(
        &app,
        "POST",
        "/settings/delete",
        Some(&c),
        Some(&format!("csrf={t}&confirm=kofi&password=a+long+enough+password")),
    )
    .await;
    assert_eq!(
        scalar(&app, &format!("SELECT COUNT(*) FROM users WHERE id = {kofi} AND deleted_at IS NOT NULL")).await,
        1
    );
    assert_eq!(scalar(&app, &format!("SELECT COUNT(*) FROM activity_hours WHERE user_id = {kofi}")).await, 0);
}

/// Day `b` is 10 days ago. Against the day before it, on `b`:
///
/// - sam signs up (at 02:00 UTC: still the day before in Chicago) — new;
/// - lin was active on b-1 and b — retained;
/// - kofi was last active on b-40 and is back on b — resurrected;
/// - ida was active on b-1 and not on b — lapsed;
/// - ned was last active on b-28, so b is his 28th day without — churned.
///
/// Team Red (kofi, lin) is changed on b after a long quiet; ada (Administrator) is in Chicago.
async fn history() -> (App, i64, i64) {
    let (app, _) = with_ada(false).await;
    let b = today() - 10;
    let ada: i64 = scalar(&app, "SELECT id FROM users WHERE username = 'ada'").await;
    exec(&app, &format!("UPDATE users SET created_at = {} WHERE id = {ada}", (b - 100) * 86_400)).await;
    exec(&app, &format!("UPDATE user_calendar SET time_zone = 'America/Chicago' WHERE user_id = {ada}")).await;
    let mut ids = std::collections::HashMap::new();
    for name in ["sam", "lin", "kofi", "ida", "ned"] {
        let id = add_user(&app, name, false).await;
        exec(&app, &format!("UPDATE users SET created_at = {} WHERE id = {id}", (b - 60) * 86_400 + 12 * 3_600)).await;
        ids.insert(name, id);
    }
    exec(&app, &format!("UPDATE users SET created_at = {} WHERE id = {}", b * 86_400 + 2 * 3_600, ids["sam"])).await;
    let noon = |d: i64| d * 24 + 12;
    for (name, hour) in [
        ("sam", b * 24 + 2),
        ("lin", noon(b - 1)),
        ("lin", noon(b)),
        ("kofi", noon(b - 40)),
        ("kofi", noon(b)),
        ("ida", noon(b - 1)),
        ("ned", noon(b - 28)),
    ] {
        exec(&app, &format!("INSERT INTO activity_hours (user_id, hour) VALUES ({}, {hour})", ids[name])).await;
    }
    let red = team_with(&app, "Red", None, &[ids["kofi"], ids["lin"]]).await;
    exec(&app, &format!("UPDATE teams SET created_at = {} WHERE id = {red}", (b - 60) * 86_400)).await;
    exec(&app, &format!("UPDATE team_members SET joined_at = {} WHERE team_id = {red}", (b - 50) * 86_400)).await;
    exec(
        &app,
        &format!(
            "INSERT INTO team_events (team_id, actor_id, kind, at) VALUES ({red}, {}, 'renamed', {})",
            ids["kofi"],
            noon(b) * 3_600
        ),
    )
    .await;
    (app, b, red)
}

#[tokio::test]
async fn st2_the_catch_up_fills_in_the_past_and_keeps_teams_history() {
    let (app, b, red) = history().await;
    let n = stats::catch_up(&app.state).await.unwrap();
    assert_eq!(n as i64, today() - (b - 60), "team members for each day since the first team");
    assert_eq!(stats::catch_up(&app.state).await.unwrap(), 0, "each day once");
    // Sign-up hours were filled in (sam's is the one already there).
    let ned: i64 = scalar(&app, "SELECT id FROM users WHERE username = 'ned'").await;
    assert_eq!(scalar(&app, &format!("SELECT COUNT(*) FROM activity_hours WHERE user_id = {ned}")).await, 2);
    // Team activity is copied out, so it outlasts the team's own records.
    exec(&app, &format!("DELETE FROM team_events WHERE team_id = {red}")).await;
    assert_eq!(scalar(&app, &format!("SELECT COUNT(*) FROM team_activity_hours WHERE team_id = {red}")).await, 1);
    assert_eq!(scalar(&app, &format!("SELECT members FROM team_days WHERE team_id = {red} AND day = {b}")).await, 2);
    assert_eq!(
        scalar(&app, &format!("SELECT members FROM team_days WHERE team_id = {red} AND day = {}", b - 55)).await,
        0
    );
}

#[tokio::test]
async fn st5_the_page_shows_growth_by_day_week_and_month() {
    let (app, b, _) = history().await;
    let ada = sign_in(&app, "ada", None).await;
    for by in ["day", "week", "month"] {
        let r = send(&app, "GET", &format!("/admin/stats?by={by}&tz=utc"), Some(&ada), None).await;
        assert_eq!(r.status, StatusCode::OK);
        let body = &r.body;
        for title in
            ["Active users", "Active teams", "Median team size", "Changes to team size", "User growth", "Team growth"]
        {
            assert!(body.contains(&format!("<h3>{title}</h3>")), "{by}: {title}");
        }
        assert_eq!(body.matches(r#"<svg class="plot""#).count(), 6, "{by}");
        assert!(!body.to_lowercase().contains("people"), "{by}: users, not people");
        assert!(!body.contains(" style="), "no inline style (CSP)");
        assert!(!body.contains("Numbers</summary>"), "no folded number tables");
        for tile in [
            "Active users",
            "Active teams",
            "Median team size",
            "Sign-ups",
            "Retained",
            "Resurrected",
            "Lapsed",
            "Churned",
        ] {
            assert!(body.contains(&format!(r#"<p class="tile-label">{tile}</p>"#)), "{by}: tile {tile}");
        }
        assert!(body.contains("User growth · ") && body.contains("Team growth · "));
    }
    let body = send(&app, "GET", "/admin/stats?by=day&tz=utc", Some(&ada), None).await.body;
    let users = chart(&body, "user-growth");
    assert!(users.contains(&row(b, &["1", "1", "1", "1", "1"])), "new, retained, resurrected, lapsed, churned on b");
    assert!(!users.contains("crossing 4 weeks"), "the legend names each series; the definitions say what it is");
    let defs = &body[body.find(r#"id="defs-h""#).expect("definitions")..];
    for (name, meaning) in [
        ("Sign-ups", "New users today."),
        ("Retained users", "Active today, active previously."),
        ("Churned users", "Crossing 4 weeks of inactivity."),
        ("Lapsed teams", "Inactive today, active previously."),
    ] {
        assert!(defs.contains(&format!("{name}</dt><dd>{meaning}</dd>")), "{name}: {meaning}");
    }
    assert!(chart(&body, "team-growth").contains(&row(b, &["0", "0", "1", "0", "0"])), "Red came back on b");
    assert!(
        chart(&body, "users").contains(&row(b, &["4"])),
        "active in the 28 days to b: sam, lin, kofi, ida (ned's day left the window)"
    );
    assert!(chart(&body, "median").contains(&row(b, &["2"])));
    assert!(chart(&body, "users").contains("Viewed in the last 28 days"));
    assert!(chart(&body, "teams").contains("Modified in the last 28 days"));
}

#[tokio::test]
async fn st6_days_are_counted_in_utc_or_the_viewers_time_zone() {
    let (app, b, _) = history().await;
    let ada = sign_in(&app, "ada", None).await;
    let utc = send(&app, "GET", "/admin/stats?by=day&tz=utc", Some(&ada), None).await.body;
    let local = send(&app, "GET", "/admin/stats?by=day&tz=local", Some(&ada), None).await.body;
    assert!(local.contains(r#"tz=local" aria-current="page" title="Your time zone, from Settings › Working calendar">Local (America/Chicago)</a>"#));
    // sam signed up at 02:00 UTC on b: the evening before in Chicago.
    let signed_up = |body: &str, day: i64| {
        chart(body, "user-growth").contains(&format!(r#"<th scope="row">{}</th><td>1</td>"#, label(day)))
    };
    assert!(signed_up(&utc, b) && !signed_up(&utc, b - 1));
    assert!(signed_up(&local, b - 1) && !signed_up(&local, b));
}

#[tokio::test]
async fn st5_a_new_instance_shows_zeros_not_errors() {
    let (app, _) = with_ada(false).await;
    let ada = sign_in(&app, "ada", None).await;
    for by in ["day", "week", "month"] {
        let r = send(&app, "GET", &format!("/admin/stats?by={by}&tz=local"), Some(&ada), None).await;
        assert_eq!(r.status, StatusCode::OK, "{by}");
        assert!(r.body.contains("Median team size"));
    }
}

#[tokio::test]
async fn st7_growth_charts_show_the_series_chosen() {
    let (app, b, _) = history().await;
    let ada = sign_in(&app, "ada", None).await;
    // The legend's checkboxes send each series ticked.
    let body = send(&app, "GET", "/admin/stats?by=day&tz=utc&users=new&users=churned", Some(&ada), None).await.body;
    let users = chart(&body, "user-growth");
    assert!(users.contains(&row(b, &["1", "1"])), "only sign-ups and churned, in that order");
    assert!(
        users.contains(
            r#"<form class="pick" method="get" action="/admin/stats#chart-user-growth" data-submit-on-change>"#
        )
    );
    assert!(users.contains(r#"<input type="checkbox" name="users" value="new" checked>"#));
    assert!(users.contains(r#"<input type="checkbox" name="users" value="retained">"#), "unticked");
    assert!(users.contains(r#"<input type="checkbox" name="users" value="churned" checked>"#));
    assert_eq!(users.matches(r#"type="checkbox""#).count(), 5, "one a series");
    assert!(users.contains(r#"<button class="btn sm no-js">Show</button>"#), "without JavaScript, a button applies it");
    // The other chart's form keeps this choice, and shows all five itself.
    let teams = chart(&body, "team-growth");
    assert!(teams.contains(r#"<input type="hidden" name="users" value="new,churned">"#));
    assert!(teams.contains(&row(b, &["0", "0", "1", "0", "0"])));
    assert_eq!(teams.matches(r#"type="checkbox" name="teams" value=""#).count(), 5);
    assert_eq!(teams.matches(" checked>").count(), 5);
    // Every other link keeps the choice.
    assert!(body.contains(r#"href="/admin/stats?by=week&#38;tz=utc&#38;users=new,churned">Weekly</a>"#));
    assert!(body.contains(r#"href="/admin/stats?by=day&#38;tz=local&#38;users=new,churned" title="#));
    // Nothing ticked, or nonsense: everything.
    for q in ["users=nonsense", ""] {
        let all = send(&app, "GET", &format!("/admin/stats?by=day&tz=utc&{q}"), Some(&ada), None).await.body;
        assert!(chart(&all, "user-growth").contains(&row(b, &["1", "1", "1", "1", "1"])), "{q}");
    }
}

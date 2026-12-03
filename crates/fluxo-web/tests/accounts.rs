//! Phase 1: first-time setup, sign-up modes and invitations, 2FA setup and recovery codes, Settings.

mod common;
use common::*;

use axum::http::StatusCode;
use fluxo_web::auth::totp;
use fluxo_web::now;

fn signup_form(token: &str, username: &str) -> String {
    format!("csrf={token}&username={}&password=a+long+enough+password&confirm=a+long+enough+password", enc(username))
}

fn setup_form(token: &str, setup: &str, username: &str) -> String {
    format!("{}&setup_token={setup}", signup_form(token, username))
}

#[tokio::test]
async fn first_person_sets_up_the_instance_as_administrator() {
    let app = empty().await;
    for path in ["/", "/login", "/settings", "/signup"] {
        assert_eq!(send(&app, "GET", path, None, None).await.location.as_deref(), Some("/setup"), "{path}");
    }
    assert_eq!(send(&app, "GET", "/static/styles.css", None, None).await.status, StatusCode::OK);

    // Without the link from the server's log, setup is closed.
    let r = send(&app, "GET", "/setup", None, None).await;
    assert!(r.body.contains("Open the setup link from the server’s log"));
    assert!(!r.body.contains("Create Administrator account"));
    let r = send(&app, "GET", "/setup?token=guess", None, None).await;
    assert!(r.body.contains("Open the setup link"));
    let r = send(&app, "GET", &format!("/setup?token={}", app.state.setup_token), None, None).await;
    assert!(r.body.contains("becomes the Administrator"));
    let (anon, token) = (r.cookie.unwrap(), csrf(&r.body));
    let st = app.state.setup_token.clone();
    let r = send(
        &app,
        "POST",
        "/setup",
        Some(&anon),
        Some(&format!(
            "csrf={token}&setup_token=guess&username=ada&password=a+long+enough+password&confirm=a+long+enough+password"
        )),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "the token is checked on submit too");

    let r = send(&app, "POST", "/setup", Some(&anon), Some(&setup_form(&token, &st, "Administrator"))).await;
    assert!(r.body.contains("reserved"), "reserved names are refused");
    let r = send(
        &app,
        "POST",
        "/setup",
        Some(&anon),
        Some(&format!("csrf={token}&setup_token={st}&username=ada&password=short&confirm=short")),
    )
    .await;
    assert!(r.body.contains("at least 12"));

    let r = send(&app, "POST", "/setup", Some(&anon), Some(&setup_form(&token, &st, "Ada.L"))).await;
    assert_eq!(r.location.as_deref(), Some("/settings/2fa/setup?first=1"), "on to optional 2FA");
    let c = r.cookie.unwrap();
    let r = send(&app, "GET", "/settings", Some(&c), None).await;
    assert!(r.body.contains("Signed in as <b>ada.l</b>"));
    assert!(r.body.contains("<span class=\"pill accent\">Administrator</span>"));
    assert!(r.body.contains("id=\"adm-h\""), "Administrator section shows");

    assert_eq!(send(&app, "GET", "/setup", None, None).await.location.as_deref(), Some("/login"), "setup runs once");
}

#[tokio::test]
async fn sign_up_follows_the_administrators_choice() {
    let (app, _) = with_ada(false).await;
    let admin = sign_in(&app, "ada", None).await;
    let settings = send(&app, "GET", "/settings", Some(&admin), None).await;
    let atoken = csrf(&settings.body);

    // Default: invitation only.
    assert!(send(&app, "GET", "/signup", None, None).await.body.contains("Sign-up isn’t open"));

    // An invitation link works once.
    let r = send(&app, "POST", "/settings/admin/invites", Some(&admin), Some(&format!("csrf={atoken}&note=For+kofi")))
        .await;
    assert_eq!(r.location.as_deref(), Some("/settings"), "post, then redirect: reloading can't resubmit");
    let r = send(&app, "GET", "/settings", Some(&admin), None).await;
    assert!(r.body.contains("won’t be shown again"));
    assert!(r.body.contains(r#"<tr class="fresh" id="new-invite">"#), "the link sits with its invitation");
    let link = field(&r.body, r#"id="new-link" class="input mono grow" value=""#);
    assert!(
        !send(&app, "GET", "/settings", Some(&admin), None).await.body.contains("new-link"),
        "shown once: a reload doesn't show it again"
    );
    assert!(link.starts_with("https://fluxo.test/join/"));
    let path = link.trim_start_matches("https://fluxo.test");
    let r = send(&app, "GET", path, None, None).await;
    assert!(r.body.contains("Create your account"));
    let (anon, token) = (r.cookie.unwrap(), csrf(&r.body));
    let r = send(&app, "POST", path, Some(&anon), Some(&signup_form(&token, "ada"))).await;
    assert!(r.body.contains("taken"), "existing username refused, link still usable");
    let r = send(&app, "POST", path, Some(&anon), Some(&signup_form(&token, "kofi"))).await;
    assert_eq!(r.location.as_deref(), Some("/settings/2fa/setup?first=1"));
    assert!(send(&app, "GET", path, None, None).await.body.contains("can’t be used"), "single use");
    let r = send(&app, "GET", "/settings", Some(&admin), None).await;
    assert!(r.body.contains("Used by kofi"));
    let kofi = sign_in(&app, "kofi", None).await;
    assert!(
        !send(&app, "GET", "/settings", Some(&kofi), None).await.body.contains("id=\"adm-h\""),
        "members don’t see it"
    );

    // Members can't change Administrator settings.
    let ktoken = csrf(&send(&app, "GET", "/settings", Some(&kofi), None).await.body);
    let r = send(&app, "POST", "/settings/admin/signup", Some(&kofi), Some(&format!("csrf={ktoken}&mode=open"))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Revoked links stop working.
    send(&app, "POST", "/settings/admin/invites", Some(&admin), Some(&format!("csrf={atoken}&note="))).await;
    let r = send(&app, "GET", "/settings", Some(&admin), None).await;
    let path2 = field(&r.body, r#"id="new-link" class="input mono grow" value=""#).replace("https://fluxo.test", "");
    let id = field(&r.body, r#"name="invite" value=""#);
    send(&app, "POST", "/settings/admin/invites/revoke", Some(&admin), Some(&format!("csrf={atoken}&invite={id}")))
        .await;
    assert!(send(&app, "GET", &path2, None, None).await.body.contains("can’t be used"));

    // Open: anyone can sign up, and the sign-in page offers it.
    send(&app, "POST", "/settings/admin/signup", Some(&admin), Some(&format!("csrf={atoken}&mode=open"))).await;
    let r = send(&app, "GET", "/login", None, None).await;
    assert!(r.body.contains("Create an account"));
    let r = send(&app, "GET", "/signup", None, None).await;
    let (anon, token) = (r.cookie.unwrap(), csrf(&r.body));
    let r = send(&app, "POST", "/signup", Some(&anon), Some(&signup_form(&token, "lin"))).await;
    assert_eq!(r.location.as_deref(), Some("/settings/2fa/setup?first=1"));

    // Closed: no sign-up, and even fresh invitation links don't work.
    send(&app, "POST", "/settings/admin/invites", Some(&admin), Some(&format!("csrf={atoken}&note="))).await;
    let r = send(&app, "GET", "/settings", Some(&admin), None).await;
    let path3 = field(&r.body, r#"id="new-link" class="input mono grow" value=""#).replace("https://fluxo.test", "");
    send(&app, "POST", "/settings/admin/signup", Some(&admin), Some(&format!("csrf={atoken}&mode=closed"))).await;
    assert!(send(&app, "GET", "/signup", None, None).await.body.contains("Sign-up isn’t open"));
    assert!(send(&app, "GET", &path3, None, None).await.body.contains("can’t be used"));
}

#[tokio::test]
async fn turning_on_2fa_gives_recovery_codes_that_work_once() {
    let (app, _) = with_ada(false).await;
    let c = sign_in(&app, "ada", None).await;
    let r = send(&app, "GET", "/settings/2fa/setup", Some(&c), None).await;
    assert!(r.body.contains("data:image/png;base64,"), "QR code");
    assert!(r.body.contains(r#"<p class="secret">"#), "typed key for manual entry");
    let token = csrf(&r.body);
    // The pending secret is stored sealed; read it the way the server does.
    let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'ada'").fetch_one(&app.db).await.unwrap();
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT totp_pending_enc FROM users WHERE id = ?")
        .bind(id)
        .fetch_one(&app.db)
        .await
        .unwrap();
    let secret = app.secrets.open(&format!("totp-pending:{id}"), &sealed).unwrap();
    // Reloading keeps the same pending secret.
    send(&app, "GET", "/settings/2fa/setup", Some(&c), None).await;
    let again: Vec<u8> = sqlx::query_scalar("SELECT totp_pending_enc FROM users WHERE id = ?")
        .bind(id)
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(app.secrets.open(&format!("totp-pending:{id}"), &again).unwrap(), secret);

    let r =
        send(&app, "POST", "/settings/2fa/setup", Some(&c), Some(&format!("csrf={token}&code=000000&first="))).await;
    assert!(r.body.contains("didn’t match"));
    let code = totp::code_at(&secret, now() as u64);
    let r =
        send(&app, "POST", "/settings/2fa/setup", Some(&c), Some(&format!("csrf={token}&code={code}&first="))).await;
    assert_eq!(r.location.as_deref(), Some("/settings/2fa/codes"), "post, then redirect");
    let r = send(&app, "GET", "/settings/2fa/codes", Some(&c), None).await;
    assert!(r.body.contains("Save your recovery codes"));
    let reload = send(&app, "GET", "/settings/2fa/codes", Some(&c), None).await;
    assert_eq!(reload.location.as_deref(), Some("/settings#tfa-h"), "shown once; a reload makes no new codes");
    let list = r.body.split("id=\"codes\">").nth(1).and_then(|s| s.split("</div>").next()).unwrap();
    let codes: Vec<String> = list.split("<span>").skip(1).map(|s| s[..9].to_string()).collect();
    assert_eq!(codes.len(), 8);
    assert!(codes.iter().all(|c| c.len() == 9 && &c[4..5] == "-"));

    // Signing in now needs a second step; a recovery code works once.
    let r = send(&app, "GET", "/login", None, None).await;
    let (anon, token) = (r.cookie.unwrap(), csrf(&r.body));
    let second = send(
        &app,
        "POST",
        "/login",
        Some(&anon),
        Some(&format!("csrf={token}&username=ada&password=a+long+enough+password")),
    )
    .await
    .cookie
    .unwrap();
    let token = csrf(&send(&app, "GET", "/login/recovery", Some(&second), None).await.body);
    let upper = codes[0].to_uppercase();
    let r = send(&app, "POST", "/login/recovery", Some(&second), Some(&format!("csrf={token}&code={upper}"))).await;
    assert_eq!(r.location.as_deref(), Some("/settings?done=recovery-used#tfa-h"));
    let c2 = r.cookie.unwrap();
    assert!(send(&app, "GET", "/settings", Some(&c2), None).await.body.contains("7 of 8 left"));

    let r = send(&app, "GET", "/login", None, None).await;
    let (anon, token) = (r.cookie.unwrap(), csrf(&r.body));
    let second = send(
        &app,
        "POST",
        "/login",
        Some(&anon),
        Some(&format!("csrf={token}&username=ada&password=a+long+enough+password")),
    )
    .await
    .cookie
    .unwrap();
    let token = csrf(&send(&app, "GET", "/login/recovery", Some(&second), None).await.body);
    let r =
        send(&app, "POST", "/login/recovery", Some(&second), Some(&format!("csrf={token}&code={}", codes[0]))).await;
    assert!(r.body.contains("works only once"));

    // Turning 2FA off needs the password and a current code.
    let token = csrf(&send(&app, "GET", "/settings", Some(&c2), None).await.body);
    let r =
        send(&app, "POST", "/settings/2fa/off", Some(&c2), Some(&format!("csrf={token}&password=wrong&code=000000")))
            .await;
    assert_eq!(r.location.as_deref(), Some("/settings?error=2fa-off#tfa-h"));
    let fresh = totp::code_at(&secret, now() as u64 + 30);
    let r = send(
        &app,
        "POST",
        "/settings/2fa/off",
        Some(&c2),
        Some(&format!("csrf={token}&password=a+long+enough+password&code={fresh}")),
    )
    .await;
    assert_eq!(r.location.as_deref(), Some("/settings?done=2fa-off#tfa-h"));
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM recovery_codes").fetch_one(&app.db).await.unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn settings_save_and_validate() {
    let (app, _) = with_ada(false).await;
    let c = sign_in(&app, "ada", None).await;
    let other = sign_in(&app, "ada", None).await;
    let r = send(&app, "GET", "/settings", Some(&c), None).await;
    let token = csrf(&r.body);
    assert!(r.body.contains("Sign out all other sessions"));

    // Theme is stored in the account and rendered into every page.
    send(&app, "POST", "/settings/theme", Some(&c), Some(&format!("csrf={token}&theme=dark"))).await;
    assert!(send(&app, "GET", "/", Some(&c), None).await.body.contains(r#"<html lang="en" data-theme="dark">"#));
    assert!(
        send(&app, "GET", "/", Some(&other), None).await.body.contains(r#"data-theme="dark""#),
        "follows to other devices"
    );

    // Calendar.
    let r =
        send(&app, "POST", "/settings/calendar", Some(&c), Some(&format!("csrf={token}&time_zone=Europe%2FLisbon")))
            .await;
    assert_eq!(r.location.as_deref(), Some("/settings?error=calendar-none#cal-h"));
    let r = send(
        &app,
        "POST",
        "/settings/calendar",
        Some(&c),
        Some(&format!("csrf={token}&d0=1&d2=1&time_zone=Europe%2FLisbon")),
    )
    .await;
    assert_eq!(r.location.as_deref(), Some("/settings?done=calendar#cal-h"));

    // Days off are added a day or a range at a time, and shown as ranges.
    let off = |q: &str| format!("csrf={token}&{q}");
    for (q, to) in [
        ("action=add&from=2026-12-24&to=2026-12-20", "/settings?error=off-dates"),
        ("action=add&from=2026-02-30&to=", "/settings?error=off-dates"),
        ("action=add&from=2026-01-01&to=2027-06-01", "/settings?error=off-long"),
        ("action=add&from=2026-12-24&to=2027-01-01", "/settings?done=off-added"),
        ("action=add&from=2026-11-27&to=", "/settings?done=off-added"),
        ("action=remove&from=2026-12-28&to=2026-12-28", "/settings?done=off-removed"),
    ] {
        let r = send(&app, "POST", "/settings/calendar/days-off", Some(&c), Some(&off(q))).await;
        assert_eq!(r.location.as_deref(), Some(to), "{q}");
    }
    let (mask, days): (i64, String) =
        sqlx::query_as("SELECT workdays_mask, days_off FROM user_calendar").fetch_one(&app.db).await.unwrap();
    assert_eq!(mask, 0b101);
    assert_eq!(days.matches("2026-").count() + days.matches("2027-").count(), 9, "{days}");
    let page = send(&app, "GET", "/settings", Some(&c), None).await.body;
    for chip in ["Nov 27, 2026<form", "Dec 24, 2026 – Dec 27, 2026<form", "Dec 29, 2026 – Jan 1, 2027<form"] {
        assert!(page.contains(chip), "{chip}");
    }

    // Changing the password signs out other devices.
    let r = send(
        &app,
        "POST",
        "/settings/password",
        Some(&c),
        Some(&format!("csrf={token}&current=nope&new=another+long+password&confirm=another+long+password")),
    )
    .await;
    assert_eq!(r.location.as_deref(), Some("/settings?error=password-current#pw-h"));
    let r = send(
        &app,
        "POST",
        "/settings/password",
        Some(&c),
        Some(&format!(
            "csrf={token}&current=a+long+enough+password&new=another+long+password&confirm=another+long+password"
        )),
    )
    .await;
    assert_eq!(r.location.as_deref(), Some("/settings?done=password#pw-h"));
    assert_eq!(send(&app, "GET", "/", Some(&other), None).await.location.as_deref(), Some("/login"));
    assert_eq!(send(&app, "GET", "/", Some(&c), None).await.status, StatusCode::OK, "this device stays signed in");
}

#[tokio::test]
async fn administrator_code_gets_a_locked_out_person_back_in() {
    let (app, _) = with_ada(false).await;
    add_user(&app, "kofi", false).await;
    let kofi_before = sign_in(&app, "kofi", None).await;
    let admin = sign_in(&app, "ada", None).await;
    let token = csrf(&send(&app, "GET", "/settings", Some(&admin), None).await.body);

    // Each post redirects; what it made is shown once on the page that follows.
    let issue = |who: &'static str| {
        let (app, admin, token) = (&app, admin.clone(), token.clone());
        async move {
            let r = send(
                app,
                "POST",
                "/settings/admin/recovery",
                Some(&admin),
                Some(&format!("csrf={token}&username={who}")),
            )
            .await;
            let to = r.location.expect("redirects");
            let page = to.split('#').next().unwrap_or_default().to_string();
            (to, send(app, "GET", &page, Some(&admin), None).await.body)
        }
    };
    let (to, body) = issue("ada").await;
    assert_eq!(to, "/settings?error=recovery-self#rec-h");
    assert!(body.contains("can’t generate a recovery code for yourself"));
    let (_, body) = issue("nobody").await;
    assert!(body.contains(r#"value="nobody""#), "the username stays in the box");
    let (to, body) = issue("Kofi").await;
    assert_eq!(to, "/settings");
    let first = field(&body, r#"id="issued-code" class="code-field" value=""#);
    let (_, r) = issue("kofi").await;
    let code = field(&r, r#"id="issued-code" class="code-field" value=""#);
    assert_ne!(first, code);
    assert!(r.contains("Cancelled"), "a new code cancels the earlier one");

    let r = send(&app, "GET", "/locked", None, None).await;
    let (anon, t) = (r.cookie.unwrap(), csrf(&r.body));
    let r = send(&app, "POST", "/locked", Some(&anon), Some(&format!("csrf={t}&username=kofi&code={first}"))).await;
    assert!(r.body.contains("don’t match"), "cancelled code refused");
    let lower = code.to_lowercase().replace('-', " ");
    let r =
        send(&app, "POST", "/locked", Some(&anon), Some(&format!("csrf={t}&username=kofi&code={}", enc(&lower)))).await;
    assert_eq!(r.location.as_deref(), Some("/reset-password"));
    let kofi = r.cookie.unwrap();
    assert_eq!(
        send(&app, "GET", "/", Some(&kofi_before), None).await.location.as_deref(),
        Some("/login"),
        "old sessions ended"
    );

    // Every page leads to "Set a new password" until it's done.
    assert_eq!(send(&app, "GET", "/settings", Some(&kofi), None).await.location.as_deref(), Some("/reset-password"));
    let r = send(&app, "GET", "/reset-password", Some(&kofi), None).await;
    assert!(r.body.contains("Two-factor authentication is now off"));
    let t = csrf(&r.body);
    let r = send(
        &app,
        "POST",
        "/reset-password",
        Some(&kofi),
        Some(&format!("csrf={t}&new=a+brand+new+password&confirm=a+brand+new+password")),
    )
    .await;
    assert_eq!(r.location.as_deref(), Some("/settings/2fa/setup?first=1"));
    assert_eq!(send(&app, "GET", "/", Some(&kofi), None).await.status, StatusCode::OK);

    // The code worked once.
    let r = send(&app, "GET", "/locked", None, None).await;
    let (anon, t) = (r.cookie.unwrap(), csrf(&r.body));
    let r = send(&app, "POST", "/locked", Some(&anon), Some(&format!("csrf={t}&username=kofi&code={code}"))).await;
    assert!(r.body.contains("don’t match"));
    assert!(send(&app, "GET", "/settings", Some(&admin), None).await.body.contains(">Used<"));
}

#[tokio::test]
async fn goals_page_exists() {
    let (app, _) = with_ada(false).await;
    let c = sign_in(&app, "ada", None).await;
    let r = send(&app, "GET", "/goals", Some(&c), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains(r#"href="/goals" aria-current="page""#));
}

#[tokio::test]
async fn open_sign_up_makes_at_most_five_accounts_an_hour_from_one_address() {
    let (app, _) = with_ada(false).await;
    let admin = sign_in(&app, "ada", None).await;
    let atoken = csrf(&send(&app, "GET", "/settings", Some(&admin), None).await.body);
    send(&app, "POST", "/settings/admin/signup", Some(&admin), Some(&format!("csrf={atoken}&mode=open"))).await;
    let attempt = |name: String| {
        let app = &app;
        async move {
            let r = send(app, "GET", "/signup", None, None).await;
            let (anon, token) = (r.cookie.unwrap(), csrf(&r.body));
            send(app, "POST", "/signup", Some(&anon), Some(&signup_form(&token, &name))).await
        }
    };
    // A form mistake doesn't count: nothing was hashed.
    let r = send(&app, "GET", "/signup", None, None).await;
    let (anon, token) = (r.cookie.unwrap(), csrf(&r.body));
    let short = format!("csrf={token}&username=nia&password=short&confirm=short");
    assert!(send(&app, "POST", "/signup", Some(&anon), Some(&short)).await.body.contains("role=\"alert\""));
    for n in 0..fluxo_web::SIGNUPS_PER_HOUR {
        assert!(attempt(format!("user{n}")).await.location.is_some(), "account {n} made");
    }
    let r = attempt("one-too-many".into()).await;
    assert!(r.location.is_none());
    assert!(r.body.contains("Too many accounts were made from this address"), "{}", r.body);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE username = 'one-too-many'")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

//! The way to Google and back.

use std::{fs, fs::File, sync::Arc, sync::Mutex};

use axum::http::{StatusCode, header};

use crate::{
    common::{EMAIL, HTTPS, PASSWORD, TestApp, location, text},
    provider::{GOOGLE, Google},
};

const STATES: &str = "SELECT COUNT(*) FROM oauth_states";
const AUTHORIZE: &str = "/oauth/authorize?client_id=https%3A%2F%2Fclaude.ai%2Foauth%2Fclient\
    &redirect_uri=https%3A%2F%2Fclaude.ai%2Fapi%2Fmcp%2Fcallback\
    &resource=https%3A%2F%2Fnotes.example.com%2Fmcp&state=a%2Bb+c";

#[tokio::test]
async fn without_configuration_there_is_no_google() {
    let app = TestApp::new().await;
    for path in ["/auth/google", "/auth/google/callback?state=a&code=b"] {
        assert_eq!(app.get(path, "").await.status(), StatusCode::NOT_FOUND);
    }
    assert!(!text(app.get("/login", "").await).await.contains("Google"));
}

#[tokio::test]
async fn request_to_google_is_complete() {
    let google = Google::new().await;
    let started = google.start("/auth/google", "").await;
    assert_eq!(started.url.path(), "/authorize");
    for (name, value) in [
        ("response_type", "code"),
        ("client_id", "client-id"),
        ("scope", "openid email profile"),
        ("code_challenge_method", "S256"),
        ("redirect_uri", "http://localhost:8080/auth/google/callback"),
    ] {
        assert_eq!(started.parameter(name), value);
    }
}

#[tokio::test]
async fn browser_cookie_is_host_only_and_secure_on_https() {
    let google = Google::new().await;
    let response = google.app.get("/auth/google", "").await;
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("mydrawers_google="));
    assert!(cookie.ends_with("; Max-Age=600; Path=/; HttpOnly; SameSite=Lax"));

    let mut https = TestApp::with(&[HTTPS, GOOGLE].concat()).await;
    let issuer = google.app.state.config.google.clone().unwrap().issuer;
    let config = Arc::get_mut(&mut https.state.config).unwrap();
    config.google.as_mut().unwrap().issuer = issuer;
    let response = https.get("/auth/google", "").await;
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("__Host-mydrawers_google="));
    assert!(cookie.ends_with("; Path=/; HttpOnly; SameSite=Lax; Secure"));
}

#[tokio::test]
async fn sign_ins_started_in_two_tabs_both_work() {
    let google = Google::new().await;
    google
        .app
        .execute("UPDATE users SET google_sub = 'google-ion'")
        .await;
    let first = google.start("/auth/google?next=/first", "").await;
    let second = google
        .start("/auth/google?next=/second", &first.browser)
        .await;
    assert_eq!(second.browser, first.browser);
    for (started, page) in [(&second, "/second"), (&first, "/first")] {
        let code = google.approve(started, |_| {});
        let response = google.callback(started, &code, &second.browser).await;
        assert_eq!(location(&response), page);
    }

    // Only a value that the app could have made is kept.
    for forged in ["mydrawers_google=", "mydrawers_google=guessable"] {
        let started = google.start("/auth/google", forged).await;
        assert_eq!(started.browser.len(), first.browser.len(), "{forged}");
    }
}

#[tokio::test]
async fn returns_to_the_requested_page_only_on_this_site() {
    let google = Google::new().await;
    google
        .app
        .execute("UPDATE users SET google_sub = 'google-ion'")
        .await;
    let login = mydrawers::auth::next::login_url(AUTHORIZE);
    let page = text(google.app.get(&login, "").await).await;
    let link = mydrawers::auth::next::google_url(AUTHORIZE);
    assert!(page.contains(&format!(r#"href="{link}""#)), "{page}");

    let response = google.sign_in(&link, "", |_| {}).await;
    assert_eq!(location(&response), AUTHORIZE);
    for next in ["https://evil.example", "//evil.example", "/%5Cevil.example"] {
        let path = format!("/auth/google?next={next}");
        let response = google.sign_in(&path, "", |_| {}).await;
        assert_eq!(location(&response), "/", "{next}");
    }
}

#[tokio::test]
async fn cancelling_leads_back_to_the_login_page() {
    let google = Google::new().await;
    let started = google.start("/auth/google?next=/notes", "").await;
    let state = started.parameter("state");
    let path = format!("/auth/google/callback?state={state}&error=access_denied");
    let page = text(google.app.get(&path, &started.browser).await).await;
    assert!(page.contains("Google sign-in was cancelled."));
    assert!(page.contains(r#"name="next" value="/notes""#));
    assert_eq!(google.app.number(STATES).await, 0);
}

#[tokio::test]
async fn unreachable_provider_leaves_the_password_login() {
    let mut app = TestApp::with(GOOGLE).await;
    let config = Arc::get_mut(&mut app.state.config).unwrap();
    // Nothing listens on this port.
    config.google.as_mut().unwrap().issuer = "http://127.0.0.1:1".to_owned();
    let response = app.get("/auth/google", "").await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(text(response).await.contains(r#"action="/login""#));
    assert_eq!(app.number(STATES).await, 0);
}

#[tokio::test]
async fn starts_are_limited_apart_from_passwords() {
    let google = Google::new().await;
    let app = &google.app;
    for _ in 0..30 {
        google.start("/auth/google", "").await;
    }
    app.execute("UPDATE oauth_states SET expires_at = unixepoch()")
        .await;
    let limited = app.get("/auth/google", "").await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().contains_key(header::RETRY_AFTER));
    assert_eq!(location(&app.login(EMAIL, PASSWORD).await), "/");

    app.execute("UPDATE login_attempts SET created_at = created_at - 900")
        .await;
    google.start("/auth/google", "").await;
    // The expired ones were cleaned up.
    assert_eq!(app.number(STATES).await, 1);
}

#[tokio::test]
async fn log_has_no_secrets() {
    let google = Google::new().await;
    let directory = tempfile::tempdir().unwrap();
    let log = directory.path().join("log");
    let subscriber = tracing_subscriber::fmt()
        .with_writer(Mutex::new(File::create(&log).unwrap()))
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let invite = google.app.invite("ion@example.com").await;
    google.app.get(&format!("/invite/{invite}"), "").await;
    let path = format!("/auth/google?invite={invite}");
    let started = google.start(&path, "").await;
    let code = google.issue(&started, "secret-token".to_owned());
    google.callback(&started, &code, &started.browser).await;

    let log = fs::read_to_string(&log).unwrap();
    assert!(log.contains("Google sign-in failed"), "{log}");
    let browser = started.browser.split_once('=').unwrap().1;
    for secret in [
        &invite,
        &code,
        &started.parameter("state"),
        &started.parameter("nonce"),
        browser,
        "secret-token",
        "client-secret",
    ] {
        assert!(!log.contains(secret), "{log}");
    }
}

use axum::{body::Body, http::Request, http::StatusCode, http::header, response::Response};
use mydrawers::{
    auth::{google::account::unlink, session},
    repo::users::{self, Role},
};

use crate::{
    common::{cookie, form_as, location, text},
    provider::Google,
};

const LINK: &str = "/auth/google?link=1&next=/settings";
const LINKED: &str = "SELECT COUNT(*) FROM users WHERE google_sub = 'google-ion'";

/// The cookie of a second user.
async fn session_of_maria(google: &Google) -> String {
    let db = &google.app.state.db;
    let maria = users::insert(
        db,
        "maria@example.com",
        "Maria",
        Role::Member,
        Some("hash"),
        None,
    );
    let maria = maria.await.unwrap();
    let token = session::create(db, &maria, None).await.unwrap().unwrap();
    format!("mydrawers_session={}", token.expose())
}

async fn assert_not_linked(response: Response) -> String {
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let page = text(response).await;
    assert!(page.contains("This Google account could not be linked."));
    page
}

#[tokio::test]
async fn signed_in_user_links_google_and_then_uses_it() {
    let google = Google::new().await;
    let session = google.app.session().await;
    let started = google.start(LINK, &session).await;
    // The user must see which Google account is about to get access.
    assert_eq!(started.parameter("prompt"), "select_account");

    let linked = google.sign_in(LINK, &session, |_| {}).await;
    assert_eq!(location(&linked), "/settings");
    let signed_in = google.sign_in("/auth/google", "", |_| {}).await;
    let home = google.app.get("/", &cookie(&signed_in)).await;
    assert!(text(home).await.contains("Ana"));

    // Linking the same account again is harmless; another one does not silently replace it.
    let again = google.sign_in(LINK, &session, |_| {}).await;
    assert_eq!(location(&again), "/settings");
    let other = google.sign_in(LINK, &session, |claims| claims["sub"] = "other".into());
    assert_not_linked(other.await).await;
    assert_eq!(google.app.number(LINKED).await, 1);
}

#[tokio::test]
async fn linking_needs_the_session_that_started_it() {
    let google = Google::new().await;
    let ana = google.app.session().await;
    let maria = session_of_maria(&google).await;
    for session in ["", &maria] {
        let started = google.start(LINK, &ana).await;
        let code = google.approve(&started, |_| {});
        let cookies = format!("{session}; {}", started.browser);
        assert_not_linked(google.callback(&started, &code, &cookies).await).await;
        assert_eq!(google.app.number(LINKED).await, 0);
    }
}

#[tokio::test]
async fn google_account_belongs_to_a_single_user() {
    let google = Google::new().await;
    let ana = google.app.session().await;
    let maria = session_of_maria(&google).await;
    let linked = google.sign_in(LINK, &ana, |_| {}).await;
    assert_eq!(location(&linked), "/settings");
    let page = assert_not_linked(google.sign_in(LINK, &maria, |_| {}).await).await;
    // On the page where it started, which still offers it.
    assert!(page.contains("You sign in as maria@example.com.") && page.contains("Link Google"));
    assert_eq!(google.app.number(LINKED).await, 1);
}

#[tokio::test]
async fn only_the_own_pages_can_start_linking() {
    let google = Google::new().await;
    let session = google.app.session().await;
    let start = async |site: &str, cookies: &str| {
        let request = Request::get(LINK)
            .header("sec-fetch-site", site)
            .header(header::COOKIE, cookies);
        let request = request.body(Body::empty()).unwrap();
        google.app.send(request).await
    };
    for site in ["cross-site", "same-site", "none"] {
        let refused = start(site, &session).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{site}");
    }
    let unknown_site = google.app.get(LINK, &session).await;
    assert_eq!(unknown_site.status(), StatusCode::FORBIDDEN);
    assert_eq!(location(&start("same-origin", "").await), "/login");
    let states = "SELECT COUNT(*) FROM oauth_states";
    assert_eq!(google.app.number(states).await, 0);
}

#[tokio::test]
async fn too_many_starts_are_refused_on_the_account_page() {
    let google = Google::new().await;
    let session = google.app.session().await;
    for _ in 0..30 {
        google.start(LINK, &session).await;
    }
    let request = Request::get(LINK)
        .header("sec-fetch-site", "same-origin")
        .header(header::COOKIE, &session);
    let limited = google.app.send(request.body(Body::empty()).unwrap()).await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().contains_key(header::RETRY_AFTER));
    let page = text(limited).await;
    assert!(page.contains("Too many attempts") && page.contains("You sign in as ana@example.com."));
}

#[tokio::test]
async fn only_the_own_page_of_a_signed_in_user_unlinks() {
    let google = Google::new().await;
    let app = &google.app;
    let session = app.session().await;
    app.execute("UPDATE users SET google_sub = 'google-ion'")
        .await;
    let unlink = "/account/google/unlink";
    assert_eq!(location(&app.post(unlink, &[]).await), "/login");
    let mut foreign = form_as(&session, unlink, &[]);
    let site = "cross-site".parse().unwrap();
    foreign.headers_mut().insert("sec-fetch-site", site);
    assert_eq!(app.send(foreign).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(app.number(LINKED).await, 1);
}

#[tokio::test]
async fn unlinking_needs_a_password() {
    let google = Google::new().await;
    let app = &google.app;
    app.execute("UPDATE users SET google_sub = 'google-ion'")
        .await;
    assert!(unlink(&app.state.db, &app.user_id).await.unwrap());
    assert_eq!(app.number(LINKED).await, 0);

    app.execute("UPDATE users SET google_sub = 'google-ion', password_hash = NULL")
        .await;
    assert!(!unlink(&app.state.db, &app.user_id).await.unwrap());
    assert_eq!(app.number(LINKED).await, 1);
}

#[tokio::test]
async fn account_page_links_and_unlinks() {
    let google = Google::new().await;
    let app = &google.app;
    let session = app.session().await;
    let page = text(app.get("/account", &session).await).await;
    assert!(page.contains("href=\"/auth/google?link=1&#38;next=/account\""));
    let linked = google.sign_in("/auth/google?link=1&next=/account", &session, |_| {});
    assert_eq!(location(&linked.await), "/account");
    let page = text(app.get("/account", &session).await).await;
    assert!(page.contains("/account/google/unlink") && !page.contains("/auth/google"));

    app.execute("UPDATE users SET password_hash = NULL").await;
    let page = text(app.get("/account", &session).await).await;
    assert!(page.contains("Google is your only way") && !page.contains("/account/google/unlink"));
    let refused = app.post_as(&session, "/account/google/unlink", &[]).await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert!(text(refused).await.contains("Set a password first"));
    assert_eq!(app.number(LINKED).await, 1);

    app.execute("UPDATE users SET password_hash = 'hash'").await;
    let unlinked = app.post_as(&session, "/account/google/unlink", &[]).await;
    assert_eq!(location(&unlinked), "/account");
    assert_eq!(app.number(LINKED).await, 0);
}

//! Who gets in.

use axum::{http::StatusCode, response::Response};

use crate::{
    common::{PASSWORD, cookie, form, location, text},
    provider::Google,
};

const LINK_ANA: &str = "UPDATE users SET google_sub = 'google-ana'";
const USERS: &str = "SELECT COUNT(*) FROM users";
const OPEN_INVITES: &str =
    "SELECT COUNT(*) FROM invites WHERE accepted_at IS NULL AND revoked_at IS NULL";

/// Signs in as Ana's Google account, which has the email of her account here.
async fn as_ana(google: &Google) -> Response {
    let ana = |claims: &mut serde_json::Value| {
        claims["sub"] = "google-ana".into();
        claims["email"] = "ana@example.com".into();
    };
    google.sign_in("/auth/google", "", ana).await
}

async fn assert_refused(response: Response) -> String {
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(!response.headers().contains_key("set-cookie"));
    let page = text(response).await;
    assert!(page.contains("This Google account cannot sign in here."));
    page
}

#[tokio::test]
async fn linked_user_signs_in_even_if_the_email_differs() {
    let google = Google::new().await;
    google.app.execute(LINK_ANA).await;
    let change = |claims: &mut serde_json::Value| claims["sub"] = "google-ana".into();
    let response = google.sign_in("/auth/google", "", change).await;
    assert_eq!(location(&response), "/");
    let home = google.app.get("/", &cookie(&response)).await;
    assert!(text(home).await.contains("Ana"));
}

#[tokio::test]
async fn every_refusal_looks_the_same() {
    let google = Google::new().await;
    let unknown = google.sign_in("/auth/google", "", |_| {}).await;
    let expected = assert_refused(unknown).await;

    // An account with the same email exists, but nobody has linked it.
    assert_eq!(assert_refused(as_ana(&google).await).await, expected);
    let linked = "SELECT COUNT(google_sub) FROM users";
    assert_eq!(google.app.number(linked).await, 0);

    google.app.execute(LINK_ANA).await;
    google.app.execute("UPDATE users SET disabled_at = 1").await;
    assert_eq!(assert_refused(as_ana(&google).await).await, expected);
    assert_eq!(google.app.number("SELECT COUNT(*) FROM sessions").await, 0);
}

#[tokio::test]
async fn invited_person_gets_an_account_without_a_password() {
    let google = Google::new().await;
    let app = &google.app;
    let token = app.invite("ion@example.com").await;
    let page = text(app.get(&format!("/invite/{token}"), "").await).await;
    let link = format!("/auth/google?invite={token}");
    assert!(page.contains(&format!(r#"href="{link}""#)));

    let response = google.sign_in(&link, "", |_| {}).await;
    assert_eq!(location(&response), "/");
    let home = app.get("/", &cookie(&response)).await;
    assert!(text(home).await.contains("Ion"));
    let created = "SELECT COUNT(*) FROM users WHERE email = 'ion@example.com'
        AND role = 'member' AND google_sub = 'google-ion' AND password_hash IS NULL";
    assert_eq!(app.number(created).await, 1);
    assert_eq!(app.number(OPEN_INVITES).await, 0);

    let used = app.get(&link, "").await;
    assert_eq!(used.status(), StatusCode::NOT_FOUND);
    let again = google.sign_in("/auth/google", "", |_| {}).await;
    assert_eq!(location(&again), "/");
    assert_eq!(app.number(USERS).await, 2);
}

#[tokio::test]
async fn invitation_is_only_for_the_invited_email() {
    let google = Google::new().await;
    let token = google.app.invite("maria@example.com").await;
    let path = format!("/auth/google?invite={token}");
    // Google must not pick the wrong account by itself again.
    let started = google.start(&path, "").await;
    assert_eq!(started.parameter("prompt"), "select_account");
    let refused = google.sign_in(&path, "", |_| {}).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert!(!refused.headers().contains_key("set-cookie"));
    let message = "Choose the Google account of the invited email address.";
    assert!(text(refused).await.contains(message));
    assert_eq!(google.app.number(USERS).await, 1);
    // Maria can still use it.
    assert_eq!(google.app.number(OPEN_INVITES).await, 1);
}

#[tokio::test]
async fn invitation_is_checked_again_after_google() {
    for change in [
        "UPDATE invites SET revoked_at = 1",
        "UPDATE invites SET expires_at = unixepoch()",
        "UPDATE users SET disabled_at = 1",
    ] {
        let google = Google::new().await;
        let token = google.app.invite("ion@example.com").await;
        let path = format!("/auth/google?invite={token}");
        let started = google.start(&path, "").await;
        google.app.execute(change).await;
        let code = google.approve(&started, |_| {});
        let response = google.callback(&started, &code, &started.browser).await;
        assert_refused(response).await;
        assert_eq!(google.app.number(USERS).await, 1, "{change}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn password_and_google_together_create_a_single_user() {
    let google = Google::new().await;
    let token = google.app.invite("ion@example.com").await;
    let path = format!("/auth/google?invite={token}");
    let started = google.start(&path, "").await;
    let code = google.approve(&started, |_| {});
    let fields = [("name", "Ion"), ("password", PASSWORD)];
    let (with_password, with_google) = tokio::join!(
        google.app.send(form(&format!("/invite/{token}"), &fields)),
        google.callback(&started, &code, &started.browser),
    );
    let statuses = (with_password.status(), with_google.status());
    assert!(
        statuses == (StatusCode::SEE_OTHER, StatusCode::FORBIDDEN)
            || statuses == (StatusCode::NOT_FOUND, StatusCode::SEE_OTHER),
        "{statuses:?}"
    );
    assert_eq!(google.app.number(USERS).await, 2);
}

#[tokio::test]
async fn unusable_name_is_replaced_by_the_email() {
    let long = format!("{}@example.com", "i".repeat(120));
    // As much of it as fits in a name.
    for (email, expected) in [
        ("ion@example.com", "ion@example.com"),
        (&long, &long[..100]),
    ] {
        let google = Google::new().await;
        let token = google.app.invite(email).await;
        let path = format!("/auth/google?invite={token}");
        let nameless = |claims: &mut serde_json::Value| {
            claims["name"] = " ".into();
            claims["email"] = email.into();
        };
        let response = google.sign_in(&path, "", nameless).await;
        assert_eq!(location(&response), "/");
        let name = sqlx::query_scalar::<_, String>("SELECT name FROM users WHERE email = ?");
        let name = name.bind(email).fetch_one(&google.app.state.db).await;
        assert_eq!(name.unwrap(), expected);
    }
}

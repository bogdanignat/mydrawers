use axum::http::{StatusCode, header};

use crate::common::{EMAIL, PASSWORD, TestApp, location, text};

const NEW: &str = "a new long password";
const PATH: &str = "/account/password";

async fn change(
    app: &TestApp,
    session: &str,
    current: &str,
    new: &str,
) -> axum::response::Response {
    let fields = [("current", current), ("new", new)];
    app.post_as(session, PATH, &fields).await
}

async fn is_signed_in(app: &TestApp, session: &str) -> bool {
    app.get("/account", session).await.status() == StatusCode::OK
}

#[tokio::test]
async fn new_password_ends_the_other_sessions() {
    let app = TestApp::new().await;
    let [here, elsewhere] = [app.session().await, app.session().await];
    let changed = change(&app, &here, PASSWORD, NEW).await;
    assert_eq!(changed.status(), StatusCode::SEE_OTHER);
    let page = text(app.get(location(&changed), &here).await).await;
    assert!(page.contains("Your password was changed"));
    assert!(!is_signed_in(&app, &elsewhere).await);
    let old = app.login(EMAIL, PASSWORD).await;
    assert_eq!(old.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(app.login(EMAIL, NEW).await.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn refused_password_changes_nothing() {
    let app = TestApp::new().await;
    let [here, elsewhere] = [app.session().await, app.session().await];
    for (current, new, error) in [
        ("wrong password", NEW, "The current password is wrong."),
        ("", NEW, "The current password is wrong."),
        (PASSWORD, "short", "between 12 and 128 characters"),
    ] {
        let refused = change(&app, &here, current, new).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(text(refused).await.contains(error));
    }
    let missing = app.post_as(&here, PATH, &[("new", NEW)]).await;
    assert_eq!(missing.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(is_signed_in(&app, &elsewhere).await);
    let login = app.login(EMAIL, PASSWORD).await;
    assert_eq!(login.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn guesses_count_with_those_at_sign_in() {
    let app = TestApp::new().await;
    let session = app.session().await;
    app.login(EMAIL, "wrong password").await;
    for _ in 0..4 {
        let refused = change(&app, &session, "wrong password", NEW).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
    let limited = change(&app, &session, PASSWORD, NEW).await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().contains_key(header::RETRY_AFTER));
    assert!(text(limited).await.contains("Too many attempts"));
    let login = app.login(EMAIL, PASSWORD).await;
    assert_eq!(login.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn user_without_a_password_sets_the_first_one() {
    let app = TestApp::new().await;
    let session = app.session().await;
    app.execute("UPDATE users SET password_hash = NULL, google_sub = 'google-ana'")
        .await;
    let page = text(app.get("/account", &session).await).await;
    assert!(page.contains("Set password") && !page.contains("Current password"));
    // Google is not configured here.
    assert!(!page.contains("/auth/google") && !page.contains("/account/google"));
    let set = app.post_as(&session, PATH, &[("new", NEW)]).await;
    assert_eq!(set.status(), StatusCode::SEE_OTHER);
    assert_eq!(app.login(EMAIL, NEW).await.status(), StatusCode::SEE_OTHER);
    // From now on it is needed, even without the field.
    let again = app
        .post_as(&session, PATH, &[("new", "another long password")])
        .await;
    assert_eq!(again.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn users_change_their_name() {
    let app = TestApp::new().await;
    let session = app.session().await;
    let save = async |name| {
        app.post_as(&session, "/account/name", &[("name", name)])
            .await
    };
    assert_eq!(location(&save(" Ana Maria ").await), "/account");
    let page = text(app.get("/account", &session).await).await;
    assert!(page.contains("value=\"Ana Maria\""));
    assert_eq!(save(" ").await.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

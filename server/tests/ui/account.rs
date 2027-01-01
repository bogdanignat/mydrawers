use axum::http::{StatusCode, header};

use mydrawers::{auth::mcp_token::authenticate, repo::oauth_grants};

use crate::common::{EMAIL, PASSWORD, TestApp, cookie, location, mcp::token, text};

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
async fn new_password_ends_all_sessions_and_opens_a_new_one() {
    let app = TestApp::new().await;
    let [here, elsewhere] = [app.session().await, app.session().await];
    let changed = change(&app, &here, PASSWORD, NEW).await;
    assert_eq!(changed.status(), StatusCode::SEE_OTHER);
    let page = text(app.get(location(&changed), &cookie(&changed)).await).await;
    assert!(page.contains("Your password was changed"));
    assert!(!is_signed_in(&app, &here).await && !is_signed_in(&app, &elsewhere).await);
    let old = app.login(EMAIL, PASSWORD).await;
    assert_eq!(old.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(app.login(EMAIL, NEW).await.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn new_password_disconnects_the_apps_but_not_google() {
    let app = TestApp::new().await;
    let (db, user) = (&app.state.db, &app.user_id);
    let session = app.session().await;
    app.execute("UPDATE users SET google_sub = 'google-ana'")
        .await;
    let personal = token(db, user, "notes:read").await;
    app.execute(
        "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
         VALUES ('app', 'dcr', 'App', '[]', 0)",
    )
    .await;
    let grant = oauth_grants::insert(db, user, "app", "App", "notes:read").await;
    grant.unwrap();
    let grants = "SELECT COUNT(*) FROM oauth_grants WHERE revoked_at IS NULL";

    change(&app, &session, "wrong password", NEW).await;
    assert!(authenticate(db, &personal).await.unwrap().is_some());
    assert_eq!(app.number(grants).await, 1);
    change(&app, &session, PASSWORD, NEW).await;
    assert!(authenticate(db, &personal).await.unwrap().is_none());
    assert_eq!(app.number(grants).await, 0);
    let linked = "SELECT COUNT(google_sub) FROM users";
    assert_eq!(app.number(linked).await, 1);
}

#[tokio::test]
async fn only_the_first_password_needs_a_recent_sign_in() {
    let app = TestApp::new().await;
    let session = app.session().await;
    app.execute("UPDATE sessions SET created_at = created_at - 900")
        .await;
    let changed = change(&app, &session, PASSWORD, NEW).await;
    assert_eq!(changed.status(), StatusCode::SEE_OTHER);

    let session = cookie(&changed);
    app.execute("UPDATE sessions SET created_at = created_at - 900")
        .await;
    app.execute("UPDATE users SET password_hash = NULL, google_sub = 'google-ana'")
        .await;
    let refused = app.post_as(&session, PATH, &[("new", NEW)]).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(text(refused).await.contains("Sign out, sign in again"));
    let passwords = "SELECT COUNT(password_hash) FROM users";
    assert_eq!(app.number(passwords).await, 0);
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
    assert!(is_signed_in(&app, &here).await && is_signed_in(&app, &elsewhere).await);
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
    let [session, elsewhere] = [app.session().await, app.session().await];
    app.execute("UPDATE users SET password_hash = NULL, google_sub = 'google-ana'")
        .await;
    let set = app.post_as(&session, PATH, &[("new", NEW)]).await;
    assert_eq!(set.status(), StatusCode::SEE_OTHER);
    assert!(!is_signed_in(&app, &session).await && !is_signed_in(&app, &elsewhere).await);
    let session = cookie(&set);
    assert_eq!(app.login(EMAIL, NEW).await.status(), StatusCode::SEE_OTHER);
    // From now on it is needed, even without the field.
    let again = app
        .post_as(&session, PATH, &[("new", "another long password")])
        .await;
    assert_eq!(again.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn first_password_has_the_same_limit() {
    let app = TestApp::new().await;
    let session = app.session().await;
    app.execute("UPDATE users SET password_hash = NULL, google_sub = 'google-ana'")
        .await;
    for _ in 0..5 {
        app.login(EMAIL, "wrong password").await;
    }
    let limited = app.post_as(&session, PATH, &[("new", NEW)]).await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().contains_key(header::RETRY_AFTER));
    let passwords = "SELECT COUNT(password_hash) FROM users";
    assert_eq!(app.number(passwords).await, 0);
}

#[tokio::test]
async fn password_that_changes_meanwhile_stays() {
    for prepare in [
        "UPDATE users SET name = 'With a password'",
        "UPDATE users SET password_hash = NULL, google_sub = 'google-ana'",
    ] {
        let app = TestApp::new().await;
        let [here, elsewhere] = [app.session().await, app.session().await];
        app.execute(prepare).await;
        // The attempt is counted after the stored password was read.
        app.execute(
            "CREATE TRIGGER meanwhile AFTER INSERT ON login_attempts BEGIN
                 UPDATE users SET password_hash = 'newer';
             END",
        )
        .await;
        let refused = change(&app, &here, PASSWORD, NEW).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let page = text(refused).await;
        assert!(page.contains("Your account has changed in the meantime."));
        let newer = "SELECT COUNT(*) FROM users WHERE password_hash = 'newer'";
        assert_eq!(app.number(newer).await, 1, "{prepare}");
        assert!(is_signed_in(&app, &elsewhere).await);
    }
}

#[tokio::test]
async fn password_stays_if_no_new_session_can_be_opened() {
    let app = TestApp::new().await;
    let session = app.session().await;
    app.execute(
        "CREATE TRIGGER no_session BEFORE INSERT ON sessions BEGIN SELECT RAISE(IGNORE); END",
    )
    .await;
    let refused = change(&app, &session, PASSWORD, NEW).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(is_signed_in(&app, &session).await);
    app.execute("DROP TRIGGER no_session").await;
    let login = app.login(EMAIL, PASSWORD).await;
    assert_eq!(login.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn session_that_ends_meanwhile_changes_nothing() {
    let app = TestApp::new().await;
    let [here, elsewhere] = [app.session().await, app.session().await];
    app.execute(
        "CREATE TRIGGER meanwhile AFTER INSERT ON login_attempts BEGIN
             DELETE FROM sessions WHERE rowid = (SELECT MIN(rowid) FROM sessions);
         END",
    )
    .await;
    let refused = change(&app, &here, PASSWORD, NEW).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!is_signed_in(&app, &here).await);
    assert!(is_signed_in(&app, &elsewhere).await);
}

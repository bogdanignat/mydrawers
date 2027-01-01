mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
    response::Response,
};
use common::{EMAIL, PASSWORD, TestApp, cookie, form, location, text};
use mydrawers::{
    auth::invite::{self, Refusal},
    repo::users::Role,
};

const ION: &str = "ion@example.com";
const USERS: &str = "SELECT COUNT(*) FROM users";

fn path(token: &str) -> String {
    format!("/invite/{token}")
}

async fn accept(app: &TestApp, token: &str) -> Response {
    let fields = [("name", "Ion"), ("password", PASSWORD)];
    app.post(&path(token), &fields).await
}

/// What the list says about the only invitation.
async fn is_usable(app: &TestApp) -> bool {
    let invites = invite::list(&app.state.db).await.unwrap();
    assert_eq!(invites.len(), 1);
    invites[0].usable
}

/// Both the page and the form must refuse the token, with the page that everyone gets.
async fn assert_invalid(app: &TestApp, token: &str) {
    let users = app.number(USERS).await;
    let expected = text(app.get("/invite/unknown", "").await).await;
    assert!(expected.contains("This invitation is not valid"));
    let incomplete = app.post(&path(token), &[("name", "Ion")]).await;
    let page = app.get(&path(token), "").await;
    for response in [page, accept(app, token).await, incomplete] {
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{token}");
        assert_eq!(text(response).await, expected, "{token}");
    }
    assert_eq!(app.number(USERS).await, users);
}

#[tokio::test]
async fn invited_person_gets_an_account_and_a_session_once() {
    let app = TestApp::new().await;
    let token = app.invite(" Ion@Example.com").await;
    let page = app.get(&path(&token), "").await;
    assert_eq!(page.status(), StatusCode::OK);
    let page = text(page).await;
    assert!(page.contains(ION) && !page.contains("Google"));

    let accepted = accept(&app, &token).await;
    assert_eq!(location(&accepted), "/");
    let home = app.get("/", &cookie(&accepted)).await;
    assert!(text(home).await.contains("Ion"));
    assert_eq!(location(&app.login(ION, PASSWORD).await), "/");
    let members = "SELECT COUNT(*) FROM users WHERE role = 'member'";
    assert_eq!(app.number(members).await, 1);
    assert_invalid(&app, &token).await;
}

#[tokio::test]
async fn acceptance_ends_the_session_that_the_browser_had() {
    let app = TestApp::new().await;
    let token = app.invite(ION).await;
    let old = app.session().await;
    let accept = async |password| {
        let fields = [("name", "Ion"), ("password", password)];
        app.post_as(&old, &path(&token), &fields).await
    };
    let is_signed_in =
        async |session: &str| app.get("/account", session).await.status() == StatusCode::OK;

    let refused = accept("too short").await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(is_signed_in(&old).await);
    let new = cookie(&accept(PASSWORD).await);
    assert!(is_signed_in(&new).await && !is_signed_in(&old).await);
}

#[tokio::test]
async fn unusable_invitations_look_the_same() {
    let app = TestApp::new().await;
    assert_invalid(&app, "%FF").await;
    let token = app.invite(ION).await;
    for (change, undo) in [
        (
            "UPDATE invites SET expires_at = unixepoch()",
            "UPDATE invites SET expires_at = unixepoch() + 60",
        ),
        (
            "UPDATE invites SET revoked_at = 1",
            "UPDATE invites SET revoked_at = NULL",
        ),
        // The admin who sent it is no longer one.
        (
            "UPDATE users SET disabled_at = 1",
            "UPDATE users SET disabled_at = NULL",
        ),
        (
            "UPDATE users SET role = 'member'",
            "UPDATE users SET role = 'admin'",
        ),
    ] {
        assert!(is_usable(&app).await);
        app.execute(change).await;
        assert_invalid(&app, &token).await;
        assert!(!is_usable(&app).await, "{change}");
        app.execute(undo).await;
        let page = app.get(&path(&token), "").await;
        assert_eq!(page.status(), StatusCode::OK, "{undo}");
    }
    // Guessing tokens does not use up anyone's password attempts.
    assert_eq!(app.number("SELECT COUNT(*) FROM login_attempts").await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_acceptances_create_a_single_user() {
    let app = TestApp::new().await;
    let token = app.invite(ION).await;
    let (first, second) = tokio::join!(accept(&app, &token), accept(&app, &token));
    let mut statuses = [first.status(), second.status()];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::SEE_OTHER, StatusCode::NOT_FOUND]);
    assert_eq!(app.number(USERS).await, 2);
}

#[tokio::test]
async fn new_invitation_replaces_the_open_one() {
    let app = TestApp::new().await;
    let old = app.invite(ION).await;
    let other = app.invite("maria@example.com").await;
    let new = app.invite(ION).await;
    assert_invalid(&app, &old).await;
    for token in [&other, &new] {
        let accepted = accept(&app, token).await;
        assert_eq!(accepted.status(), StatusCode::SEE_OTHER);
    }
}

#[tokio::test]
async fn admins_see_and_revoke_invitations() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let accepted = app.invite("maria@example.com").await;
    accept(&app, &accepted).await;
    let open = app.invite(ION).await;

    let invites = invite::list(db).await.unwrap();
    let emails: Vec<_> = invites.iter().map(|invite| &invite.email).collect();
    assert_eq!(emails, [ION, "maria@example.com"]);
    assert!(invites[0].usable && !invites[1].usable);
    let week = 7 * 24 * 60 * 60;
    assert_eq!(invites[0].expires_at - invites[0].created_at, week);

    let admin = app.admin();
    let revoked = invite::revoke(db, &admin, &invites[0].id).await;
    assert_eq!(revoked.unwrap(), Ok(true));
    assert_invalid(&app, &open).await;
    // Already revoked, already accepted, unknown.
    for id in [&invites[0].id, &invites[1].id, "unknown"] {
        let revoked = invite::revoke(db, &admin, id).await;
        assert_eq!(revoked.unwrap(), Ok(false));
    }
}

#[tokio::test]
async fn former_admin_cannot_change_invitations() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let token = app.invite(ION).await;
    let id = &invite::list(db).await.unwrap()[0].id;
    // As if the request had been let in just before the change.
    let admin = app.admin();
    for (change, undo) in [
        (
            "UPDATE users SET disabled_at = 1",
            "UPDATE users SET disabled_at = NULL",
        ),
        (
            "UPDATE users SET role = 'member'",
            "UPDATE users SET role = 'admin'",
        ),
    ] {
        app.execute(change).await;
        let created = invite::create(db, &admin, ION, Role::Admin).await;
        assert_eq!(created.unwrap().unwrap_err(), Refusal::NotAdmin, "{change}");
        let revoked = invite::revoke(db, &admin, id).await;
        assert_eq!(revoked.unwrap(), Err(Refusal::NotAdmin), "{change}");
        app.execute(undo).await;
        // The earlier invitation was not touched.
        assert!(is_usable(&app).await, "{change}");
    }
    assert_eq!(accept(&app, &token).await.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn invitation_is_refused_for_an_existing_user_or_a_bad_email() {
    let app = TestApp::new().await;
    for email in [" ANA@example.com", "ion"] {
        let created = invite::create(&app.state.db, &app.admin(), email, Role::Member).await;
        let refusal = created.unwrap().unwrap_err();
        assert!(matches!(refusal, Refusal::Invalid(_)), "{email}");
    }
    assert_eq!(app.number("SELECT COUNT(*) FROM invites").await, 0);
}

#[tokio::test]
async fn invalid_fields_keep_the_invitation_usable() {
    let app = TestApp::new().await;
    let token = app.invite(ION).await;
    for (name, password) in [("<Ion>", "too short"), (" ", PASSWORD)] {
        let fields = [("name", name), ("password", password), ("email", EMAIL)];
        let refused = app.post(&path(&token), &fields).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let page = text(refused).await;
        assert!(page.contains(r#"role="alert""#) && page.contains(ION));
        assert!(!page.contains("<Ion>") && !page.contains(password));
    }
    let incomplete = app.post(&path(&token), &[("name", "Ion")]).await;
    assert_eq!(incomplete.status(), StatusCode::UNPROCESSABLE_ENTITY);
    // An email in the form changes nothing.
    let fields = [("name", "Ion"), ("password", PASSWORD), ("email", "x@y.z")];
    let accepted = app.post(&path(&token), &fields).await;
    assert_eq!(accepted.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&app.login(ION, PASSWORD).await), "/");
}

#[tokio::test]
async fn other_sites_cannot_accept_an_invitation() {
    let app = TestApp::new().await;
    let token = app.invite(ION).await;
    let mut request: Request<Body> = form(&path(&token), &[("name", "Ion")]);
    let headers = request.headers_mut();
    headers.insert("sec-fetch-site", "cross-site".parse().unwrap());
    assert_eq!(app.send(request).await.status(), StatusCode::FORBIDDEN);
}

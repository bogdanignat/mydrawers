mod common;

use axum::{
    Router,
    http::{StatusCode, header},
    routing::get,
};
use common::{EMAIL, HTTPS, PASSWORD, TestApp, location, text};
use mydrawers::auth::{extract::AdminUser, next::safe_next, session};
use tower::ServiceExt;

/// A real link of the MCP sign-in flow, with encoded and plain URLs in the query.
const AUTHORIZE: &str = "/oauth/authorize?client_id=https%3A%2F%2Fclaude.ai%2Foauth%2Fclient\
    &redirect_uri=https://claude.ai/api/mcp/callback&resource=https://notes.example.com/mcp\
    &state=a%2Bb+c";

#[tokio::test]
async fn correct_password_opens_a_new_session_each_time() {
    let app = TestApp::new().await;
    let response = app.login(" ANA@example.com", PASSWORD).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), "/");

    let (first, second) = (app.session().await, app.session().await);
    assert_ne!(first, second);
    let home = app.get("/", &format!("other=1; {first}")).await;
    assert_eq!(home.status(), StatusCode::OK);
    assert_eq!(home.headers()[header::CACHE_CONTROL], "no-store");
    // Escaped by the template.
    assert!(text(home).await.contains("Ana &#60;3"));
}

#[tokio::test]
async fn every_failure_looks_the_same() {
    let app = TestApp::new().await;
    let wrong = app.login(EMAIL, "wrong password").await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    assert!(!wrong.headers().contains_key(header::SET_COOKIE));
    let expected = text(wrong).await;
    assert!(expected.contains("Wrong email or password."));

    let unknown = app.login("ion@example.com", PASSWORD).await;
    assert_eq!(unknown.status(), StatusCode::UNAUTHORIZED);
    let unknown = text(unknown).await;
    assert_eq!(unknown.replace("ion@", "ana@"), expected);

    for change in [
        "UPDATE users SET disabled_at = 1",
        "UPDATE users SET disabled_at = NULL, password_hash = NULL",
    ] {
        app.execute(change).await;
        let refused = app.login(EMAIL, PASSWORD).await;
        assert_eq!(refused.status(), StatusCode::UNAUTHORIZED, "{change}");
        assert_eq!(text(refused).await, expected);
    }
}

#[tokio::test]
async fn cookie_is_host_only_and_secure_on_https() {
    for (vars, name, end) in [
        (&[][..], "mydrawers_session=", "SameSite=Lax"),
        (HTTPS, "__Host-mydrawers_session=", "SameSite=Lax; Secure"),
    ] {
        let app = TestApp::with(vars).await;
        let response = app.login(EMAIL, PASSWORD).await;
        let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(cookie.starts_with(name), "{name}");
        let attributes = format!("; Max-Age=2592000; Path=/; HttpOnly; {end}");
        assert!(cookie.ends_with(&attributes), "{name}");
        assert_eq!(app.get("/", cookie).await.status(), StatusCode::OK);
    }
}

#[tokio::test]
async fn unusable_sessions_are_refused() {
    let app = TestApp::new().await;
    for cookie in ["", "mydrawers_session=", "mydrawers_session=guess"] {
        assert_eq!(location(&app.get("/", cookie).await), "/login");
    }

    // The insecure name is not accepted on https, even with a valid token.
    let https = TestApp::with(HTTPS).await;
    let cookie = https.session().await;
    assert_eq!(https.get("/", &cookie).await.status(), StatusCode::OK);
    let insecure = cookie.strip_prefix("__Host-").unwrap();
    assert_eq!(location(&https.get("/", insecure).await), "/login");

    let cookie = app.session().await;
    app.execute("UPDATE users SET disabled_at = 1").await;
    assert_eq!(location(&app.get("/", &cookie).await), "/login");
    app.execute("UPDATE users SET disabled_at = NULL").await;
    assert_eq!(app.get("/", &cookie).await.status(), StatusCode::OK);

    app.execute("UPDATE sessions SET expires_at = unixepoch()")
        .await;
    assert_eq!(location(&app.get("/", &cookie).await), "/login");
    app.session().await;
    // Signing in removed the expired one.
    assert_eq!(app.number("SELECT COUNT(*) FROM sessions").await, 1);
}

#[tokio::test]
async fn logout_deletes_the_session() {
    let app = TestApp::new().await;
    let cookie = app.session().await;
    let mut request = common::form("/logout", &[]);
    request
        .headers_mut()
        .insert(header::COOKIE, cookie.parse().unwrap());
    let response = app.send(request).await;

    assert_eq!(location(&response), "/login");
    let cleared = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cleared.starts_with("mydrawers_session=; Max-Age=0; Path=/"));
    assert_eq!(app.number("SELECT COUNT(*) FROM sessions").await, 0);
    assert_eq!(location(&app.get("/", &cookie).await), "/login");
}

#[tokio::test]
async fn password_replaced_during_a_login_gets_no_session() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let hash = sqlx::query_scalar::<_, String>("SELECT password_hash FROM users");
    let verified = hash.fetch_one(db).await.unwrap();
    let created = session::create(db, &app.user_id, Some(&verified)).await;
    assert!(created.unwrap().is_some());

    app.execute("UPDATE users SET password_hash = 'new'").await;
    let created = session::create(db, &app.user_id, Some(&verified)).await;
    assert!(created.unwrap().is_none());

    app.execute("UPDATE users SET disabled_at = 1").await;
    let created = session::create(db, &app.user_id, None).await;
    assert!(created.unwrap().is_none());
}

#[tokio::test]
async fn login_returns_to_the_requested_page() {
    let app = TestApp::new().await;
    let page = text(app.get(&login_url(AUTHORIZE), "").await).await;
    let field = format!(r#"name="next" value="{}""#, AUTHORIZE.replace('&', "&#38;"));
    assert!(page.contains(&field), "{page}");

    for (next, expected) in [(AUTHORIZE, AUTHORIZE), ("//evil.example", "/"), ("", "/")] {
        let fields = [("email", EMAIL), ("password", PASSWORD), ("next", next)];
        assert_eq!(location(&app.post("/login", &fields).await), expected);
    }
}

fn login_url(next: &str) -> String {
    mydrawers::auth::next::login_url(next)
}

#[test]
fn next_accepts_only_local_paths() {
    for target in ["/", "/notes/1#top", "/a?b=//c\\d", AUTHORIZE] {
        assert_eq!(safe_next(target), Some(target));
    }
    for target in [
        "",
        "notes",
        "https://evil.example",
        "//evil.example",
        "/\\evil.example",
        "/a\\b",
        "\\/evil.example",
        " //evil.example",
        "/\t/evil.example",
        "/a\r\nSet-Cookie: b=c",
        "/a?b=\n",
        "?next=/",
        "javascript:alert(1)",
    ] {
        assert_eq!(safe_next(target), None, "{target:?}");
    }
}

#[tokio::test]
async fn admin_routes_refuse_members_and_visitors() {
    let app = TestApp::new().await;
    let cookie = app.session().await;
    let status = async |path: &str, cookie: &str| {
        let routes = Router::new()
            .route(
                "/admin",
                get(|AdminUser(user): AdminUser| async { user.name }),
            )
            .with_state(app.state.clone());
        let request = axum::http::Request::get(path).header(header::COOKIE, cookie);
        let request = request.body(axum::body::Body::empty()).unwrap();
        let response = routes.oneshot(request).await.unwrap();
        let location = response.headers().get(header::LOCATION).cloned();
        (response.status(), location)
    };

    assert_eq!(status("/admin", &cookie).await.0, StatusCode::OK);
    let (visitor, location) = status("/admin?tab=users", "").await;
    assert_eq!(visitor, StatusCode::SEE_OTHER);
    assert_eq!(location.unwrap(), "/login?next=%2Fadmin%3Ftab%3Dusers");
    app.execute("UPDATE users SET role = 'member'").await;
    assert_eq!(status("/admin", &cookie).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn unreadable_forms_are_refused_without_details() {
    let app = TestApp::new().await;
    let too_long = app.login(EMAIL, &"a".repeat(16 * 1024)).await;
    assert_eq!(too_long.status(), StatusCode::PAYLOAD_TOO_LARGE);

    let incomplete = app.post("/login", &[("email", EMAIL)]).await;
    assert_eq!(incomplete.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let page = text(incomplete).await;
    assert!(page.contains("This request could not be read."));
    assert!(!page.contains("missing field"));
}

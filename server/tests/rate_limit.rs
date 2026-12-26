mod common;

use std::{net::SocketAddr, sync::Arc};

use axum::{
    extract::ConnectInfo,
    http::{StatusCode, header},
    response::Response,
};
use common::{EMAIL, PASSWORD, TestApp, form};
use tokio::task::JoinSet;

const PROXY: &[(&str, &str)] = &[("MYDRAWERS_CLIENT_IP_HEADER", "CF-Connecting-IP")];
const LIMITED: StatusCode = StatusCode::TOO_MANY_REQUESTS;
const REFUSED: StatusCode = StatusCode::UNAUTHORIZED;

/// Fills the limit of `EMAIL` for one address, without the cost of real attempts.
async fn use_up(app: &TestApp, ip: &str) {
    for _ in 0..5 {
        insert_attempt(app, EMAIL, ip).await;
    }
}

async fn insert_attempt(app: &TestApp, email: &str, ip: &str) {
    let insert = "INSERT INTO login_attempts (email, ip, created_at) VALUES (?, ?, unixepoch())";
    let insert = sqlx::query(insert).bind(email).bind(ip);
    insert.execute(&app.state.db).await.unwrap();
}

async fn login_from(app: &TestApp, peer: &str, headers: &[&'static str]) -> StatusCode {
    let mut request = form(
        "/login",
        &[("email", EMAIL), ("password", "wrong password")],
    );
    let peer = SocketAddr::new(peer.parse().unwrap(), 50000);
    request.extensions_mut().insert(ConnectInfo(peer));
    for value in headers {
        let value = value.parse().unwrap();
        request.headers_mut().append("cf-connecting-ip", value);
    }
    app.send(request).await.status()
}

fn retry_after(response: &Response) -> i64 {
    let value = response.headers()[header::RETRY_AFTER].to_str().unwrap();
    value.parse().unwrap()
}

#[tokio::test]
async fn sixth_attempt_waits_until_the_window_has_passed() {
    let app = TestApp::new().await;
    for _ in 0..5 {
        assert_eq!(app.login(EMAIL, "wrong password").await.status(), REFUSED);
    }
    let limited = app.login(EMAIL, PASSWORD).await;
    assert_eq!(limited.status(), LIMITED);
    assert!((800..=900).contains(&retry_after(&limited)));

    app.execute("UPDATE login_attempts SET created_at = created_at - 900")
        .await;
    let accepted = app.login(EMAIL, PASSWORD).await;
    assert_eq!(accepted.status(), StatusCode::SEE_OTHER);
    // The old attempts are cleaned up and the successful one is not counted.
    assert_eq!(app.number("SELECT COUNT(*) FROM login_attempts").await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_attempts_cannot_pass_the_limit() {
    let app = Arc::new(TestApp::new().await);
    let mut attempts = JoinSet::new();
    for _ in 0..12 {
        let app = app.clone();
        attempts.spawn(async move { app.login(EMAIL, "wrong password").await.status() });
    }
    let statuses = attempts.join_all().await;
    let count = |wanted| statuses.iter().filter(|status| **status == wanted).count();
    assert_eq!((count(REFUSED), count(LIMITED)), (5, 7));
}

#[tokio::test]
async fn success_clears_only_the_own_attempts() {
    let app = TestApp::new().await;
    insert_attempt(&app, EMAIL, "192.0.2.1").await;
    insert_attempt(&app, EMAIL, "192.0.2.2").await;
    insert_attempt(&app, "ion@example.com", "192.0.2.1").await;
    app.session().await;
    assert_eq!(app.number("SELECT COUNT(*) FROM login_attempts").await, 2);
}

#[tokio::test]
async fn success_keeps_the_attempts_made_during_the_password_check() {
    let app = TestApp::new().await;
    insert_attempt(&app, EMAIL, "192.0.2.1").await;
    // Attempt 2 is the correct login; 3 and 4 arrive before its password is checked.
    app.execute(
        "CREATE TRIGGER overlap AFTER INSERT ON login_attempts WHEN NEW.id = 2 BEGIN
             INSERT INTO login_attempts (email, ip, created_at)
             VALUES (NEW.email, NEW.ip, NEW.created_at), (NEW.email, NEW.ip, NEW.created_at);
         END",
    )
    .await;
    let accepted = app.login(EMAIL, PASSWORD).await;
    assert_eq!(accepted.status(), StatusCode::SEE_OTHER);
    assert_eq!(app.number("SELECT COUNT(*) FROM login_attempts").await, 2);
    assert_eq!(app.number("SELECT MIN(id) FROM login_attempts").await, 3);

    // The ids of deleted attempts are not given to new ones.
    app.execute("DELETE FROM login_attempts").await;
    insert_attempt(&app, EMAIL, "192.0.2.1").await;
    assert_eq!(app.number("SELECT id FROM login_attempts").await, 5);
}

#[tokio::test]
async fn address_and_email_have_their_own_limits() {
    let app = TestApp::new().await;
    for attempt in 0..20 {
        insert_attempt(&app, &format!("{attempt}@example.com"), "192.0.2.1").await;
    }
    assert_eq!(login_from(&app, "192.0.2.1", &[]).await, LIMITED);
    assert_eq!(login_from(&app, "192.0.2.2", &[]).await, REFUSED);

    for attempt in 0..49 {
        insert_attempt(&app, EMAIL, &format!("198.51.100.{attempt}")).await;
    }
    assert_eq!(login_from(&app, "192.0.2.3", &[]).await, LIMITED);
}

#[tokio::test]
async fn client_ip_header_is_ignored_unless_configured() {
    let app = TestApp::new().await;
    use_up(&app, "192.0.2.1").await;
    let status = login_from(&app, "192.0.2.1", &["203.0.113.7"]).await;
    assert_eq!(status, LIMITED);

    let app = TestApp::with(PROXY).await;
    use_up(&app, "192.0.2.1").await;
    let status = login_from(&app, "192.0.2.1", &["203.0.113.7"]).await;
    assert_eq!(status, REFUSED);
    // Without exactly one valid address, the connection's address counts.
    for headers in [
        &[][..],
        &["unknown"],
        &["203.0.113.7, 203.0.113.8"],
        &["203.0.113.7", "203.0.113.8"],
    ] {
        let status = login_from(&app, "192.0.2.1", headers).await;
        assert_eq!(status, LIMITED, "{headers:?}");
    }
}

#[tokio::test]
async fn ipv6_counts_per_network_and_mapped_ipv4_per_address() {
    let app = TestApp::new().await;
    use_up(&app, "2001:db8:1:2::/64").await;
    assert_eq!(login_from(&app, "2001:db8:1:2:3::4", &[]).await, LIMITED);
    assert_eq!(login_from(&app, "2001:db8:1:3::4", &[]).await, REFUSED);

    use_up(&app, "192.0.2.1").await;
    assert_eq!(login_from(&app, "::ffff:192.0.2.1", &[]).await, LIMITED);
    assert_eq!(login_from(&app, "::ffff:192.0.2.2", &[]).await, REFUSED);
}

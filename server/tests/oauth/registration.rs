//! Dynamic Client Registration, open to anyone when it is on.

use std::net::SocketAddr;

use axum::{
    extract::ConnectInfo,
    http::{Request, StatusCode, header},
};
use serde_json::json;

use crate::{
    common::TestApp,
    connection::{CALLBACK, Connection, DCR, register},
};

const CLIENTS: &str = "SELECT COUNT(*) FROM oauth_clients";

#[tokio::test]
async fn is_off_unless_configured() {
    let app = TestApp::new().await;
    let (status, _) = register(&app, json!({ "redirect_uris": [CALLBACK] })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let metadata = app.get("/.well-known/oauth-authorization-server", "").await;
    let metadata = crate::common::text(metadata).await;
    assert!(!metadata.contains("registration_endpoint"), "{metadata}");
}

#[tokio::test]
async fn bad_metadata_is_refused() {
    let app = TestApp::with(DCR).await;
    for (client, error) in [
        (json!({}), "invalid_redirect_uri"),
        (json!({ "redirect_uris": [] }), "invalid_redirect_uri"),
        (
            json!({ "redirect_uris": vec![CALLBACK; 6] }),
            "invalid_redirect_uri",
        ),
        (
            json!({ "redirect_uris": [CALLBACK, "http://app.example/callback"] }),
            "invalid_redirect_uri",
        ),
        (
            json!({ "redirect_uris": CALLBACK }),
            "invalid_client_metadata",
        ),
        (
            json!({ "redirect_uris": [CALLBACK], "client_name": "x".repeat(16 * 1024) }),
            "invalid_client_metadata",
        ),
    ] {
        let (status, body) = register(&app, client).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body, json!({ "error": error }));
    }
    assert_eq!(app.number(CLIENTS).await, 0);

    let long = json!({ "redirect_uris": vec![CALLBACK; 5], "client_name": "x".repeat(101) });
    let (status, client) = register(&app, long).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(client["client_name"], "x".repeat(100));
}

#[tokio::test]
async fn each_address_can_register_ten_clients_an_hour() {
    let app = TestApp::with(DCR).await;
    let status = async |ip: [u8; 4]| {
        let body = json!({ "redirect_uris": [CALLBACK] }).to_string();
        let mut request = Request::post("/oauth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .body(body.into())
            .unwrap();
        let peer = ConnectInfo(SocketAddr::from((ip, 50000)));
        request.extensions_mut().insert(peer);
        app.send(request).await
    };
    let ip = [192, 0, 2, 1];
    for _ in 0..10 {
        assert_eq!(status(ip).await.status(), StatusCode::CREATED);
    }
    let limited = status(ip).await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry_after = limited.headers()[header::RETRY_AFTER].to_str().unwrap();
    assert!((3500..=3600).contains(&retry_after.parse::<i64>().unwrap()));
    assert_eq!(status([192, 0, 2, 2]).await.status(), StatusCode::CREATED);

    // A login in between cleans up only what is older than an hour.
    app.execute("UPDATE login_attempts SET created_at = created_at - 1800")
        .await;
    app.session().await;
    assert_eq!(status(ip).await.status(), StatusCode::TOO_MANY_REQUESTS);
    app.execute("UPDATE login_attempts SET created_at = created_at - 1800")
        .await;
    assert_eq!(status(ip).await.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn unused_clients_are_forgotten_after_a_week_and_used_ones_never() {
    let connection = Connection::new().await;
    let app = &connection.app;
    let (_, refresh) = connection.connect().await;
    let client = json!({ "client_name": "Unused", "redirect_uris": [CALLBACK] });
    register(app, client.clone()).await;
    app.execute("UPDATE oauth_clients SET created_at = created_at - 7 * 86400")
        .await;
    register(app, client).await;
    assert_eq!(app.number(CLIENTS).await, 2);
    assert_eq!(connection.refresh(&refresh).await.0, StatusCode::OK);
}

#[tokio::test]
async fn oldest_unused_client_makes_room_for_a_new_one() {
    let connection = Connection::new().await;
    let app = &connection.app;
    // Used and older than all others.
    connection.connect().await;
    app.execute("UPDATE oauth_clients SET created_at = created_at - 5000")
        .await;
    app.execute(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
         INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
         SELECT 'unused-' || i, 'dcr', 'App', '[]', unixepoch() - 2000 + i FROM n",
    )
    .await;
    let (status, _) = register(app, json!({ "redirect_uris": [CALLBACK] })).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(app.number(CLIENTS).await, 1001);
    let oldest = "SELECT COUNT(*) FROM oauth_clients WHERE client_id = 'unused-1'";
    assert_eq!(app.number(oldest).await, 0);
    let next = "SELECT COUNT(*) FROM oauth_clients WHERE client_id = 'unused-2'";
    assert_eq!(app.number(next).await, 1);
    assert_eq!(connection.show(&[]).await.status(), StatusCode::OK);
}

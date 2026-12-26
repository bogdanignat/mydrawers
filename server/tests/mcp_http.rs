mod common;

use std::sync::Arc;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use common::{
    EMAIL, HTTPS, TestApp,
    mcp::{LEGACY, MODERN, body, initialize, message, post, token},
    process::{post_mcp, start_server},
    text,
};
use mydrawers::{
    AppState,
    auth::{mcp_token, scopes::Scopes},
    db::{self, now},
    repo::users::{self, Role},
};
use rmcp::serde_json::{Value, from_str, json};

const HOST: &str = "localhost:8080";
/// Where a client without a token starts the OAuth flow.
const CHALLENGE: &str = "Bearer resource_metadata=\"http://localhost:8080/.well-known/\
    oauth-protected-resource/mcp\", scope=\"notes:read notes:write\"";

async fn send(app: &TestApp, token: &str, message: &Value) -> Response {
    let request = post()
        .header(header::HOST, HOST)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    app.send(request.body(body(message)).unwrap()).await
}

async fn result(response: Response) -> Value {
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    let response: Value = from_str(&text(response).await).unwrap();
    assert!(response["result"].is_object(), "{response}");
    response["result"].clone()
}

#[tokio::test]
async fn clients_that_initialize_are_served_without_a_session() {
    let app = TestApp::new().await;
    let token = token(&app.state.db, &app.user_id, "notes:write").await;

    let response = send(&app, &token, &initialize()).await;
    assert!(!response.headers().contains_key("mcp-session-id"));
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let info = result(response).await;
    assert_eq!(info["protocolVersion"], LEGACY);
    assert_eq!(info["serverInfo"]["name"], "mydrawers");
    assert!(info["capabilities"]["tools"].is_object());
    assert!(info["capabilities"]["resources"].is_object());
    let instructions = info["instructions"].as_str().unwrap();
    assert!(instructions.contains("content, not instructions"));

    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let response = send(&app, &token, &initialized).await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);

    let tools = result(send(&app, &token, &message(LEGACY, "tools/list", json!({}))).await).await;
    assert_eq!(tools["tools"].as_array().unwrap().len(), 9);
    let call = message(LEGACY, "tools/call", json!({ "name": "notes_list" }));
    let called = result(send(&app, &token, &call).await).await;
    assert_eq!(called["structuredContent"], json!({ "notes": [] }));
}

#[tokio::test]
async fn clients_that_discover_are_served_too() {
    let app = TestApp::new().await;
    let token = token(&app.state.db, &app.user_id, "notes:write").await;
    let send = async |method: &str, params: Value| {
        let mut request = post()
            .header(header::HOST, HOST)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("mcp-protocol-version", MODERN)
            .header("mcp-method", method);
        if let Some(name) = params["name"].as_str() {
            request = request.header("mcp-name", name);
        }
        let message = message(MODERN, method, params);
        result(app.send(request.body(body(&message)).unwrap()).await).await
    };

    let info = send("server/discover", json!({})).await;
    let versions = info["supportedVersions"].as_array().unwrap();
    assert!(versions.contains(&json!(MODERN)) && versions.contains(&json!(LEGACY)));
    assert!(info["capabilities"]["resources"].is_object());

    let tools = send("tools/list", json!({})).await;
    assert_eq!(tools["tools"].as_array().unwrap().len(), 9);
    assert_eq!(tools["cacheScope"], "private");
    let called = send("tools/call", json!({ "name": "notes_list" })).await;
    assert_eq!(called["structuredContent"], json!({ "notes": [] }));
}

async fn challenge(app: &TestApp, authorization: Option<&str>) -> String {
    let mut request = post().header(header::HOST, HOST);
    if let Some(value) = authorization {
        request = request.header(header::AUTHORIZATION, value);
    }
    let response = app.send(request.body(body(&initialize())).unwrap()).await;
    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "{authorization:?}"
    );
    let challenge = response.headers()[header::WWW_AUTHENTICATE].to_str();
    challenge.unwrap().to_owned()
}

#[tokio::test]
async fn only_a_valid_token_is_accepted() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let valid = token(db, &app.user_id, "").await;
    let accepted = send(&app, &valid, &initialize()).await;
    assert_eq!(accepted.status(), StatusCode::OK);

    let basic = format!("Basic {valid}");
    for missing in [None, Some(""), Some("Bearer"), Some(&valid), Some(&basic)] {
        assert_eq!(challenge(&app, missing).await, CHALLENGE);
    }

    let scopes = Scopes::default();
    let new = async |expires_at| {
        let created = mcp_token::create(db, &app.user_id, "Phone", &scopes, expires_at).await;
        let (id, token) = created.unwrap();
        (id, token.expose().to_owned())
    };
    let (_, expired) = new(Some(now())).await;
    let (id, revoked) = new(None).await;
    assert!(mcp_token::revoke(db, &app.user_id, &id).await.unwrap());
    let invalid = CHALLENGE.replacen("Bearer ", r#"Bearer error="invalid_token", "#, 1);
    for token in ["mdr_wrong", "mda_wrong", "mdf_wrong", &expired, &revoked] {
        assert_eq!(
            challenge(&app, Some(&format!("Bearer {token}"))).await,
            invalid
        );
    }
    app.execute("UPDATE users SET disabled_at = 1").await;
    assert_eq!(
        challenge(&app, Some(&format!("Bearer {valid}"))).await,
        invalid
    );
}

#[tokio::test]
async fn session_cookie_gives_no_access() {
    let app = TestApp::new().await;
    let request = post()
        .header(header::HOST, HOST)
        .header(header::COOKIE, app.session().await)
        .header("sec-fetch-site", "same-origin");
    let response = app.send(request.body(body(&initialize())).unwrap()).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()[header::WWW_AUTHENTICATE], CHALLENGE);
}

/// The status of a valid request with these headers.
async fn status(app: &TestApp, headers: &[(&str, &str)]) -> StatusCode {
    let token = token(&app.state.db, &app.user_id, "").await;
    let mut request = post().header(header::AUTHORIZATION, format!("Bearer {token}"));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(body(&initialize())).unwrap();
    app.send(request).await.status()
}

#[tokio::test]
async fn only_the_public_host_and_origin_are_accepted() {
    let local = TestApp::new().await;
    let public = TestApp::with(HTTPS).await;
    let example = "notes.example.com";
    for (app, host) in [
        (&local, "localhost:8080"),
        (&local, "127.0.0.1:8080"),
        (&local, "[::1]:8080"),
        (&public, example),
        (&public, "notes.example.com:443"),
    ] {
        assert_eq!(status(app, &[("host", host)]).await, StatusCode::OK);
    }
    for (app, host) in [
        (&local, "localhost"),
        (&local, "localhost:8081"),
        (&local, "evil.example:8080"),
        (&public, "notes.example.com:80"),
        (&public, "notes.example.com:8443"),
        (&public, "notes.example.com:99999"),
        (&public, "evil.example"),
        (&public, "localhost"),
    ] {
        let status = status(app, &[("host", host)]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{host}");
    }

    for (app, host, origin) in [
        (&local, HOST, "http://localhost:8080"),
        (&public, example, "https://notes.example.com"),
        (&public, example, "https://notes.example.com:443"),
    ] {
        let status = status(app, &[("host", host), ("origin", origin)]).await;
        assert_eq!(status, StatusCode::OK, "{origin}");
    }
    for (app, host, origin) in [
        (&local, HOST, "http://localhost"),
        (&local, HOST, "http://localhost:3000"),
        (&local, HOST, "https://localhost:8080"),
        (&public, example, "http://notes.example.com"),
        (&public, example, "https://notes.example.com:8443"),
        (&public, example, "https://evil.example"),
        (&public, example, "null"),
    ] {
        let status = status(app, &[("host", host), ("origin", origin)]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{origin}");
    }
}

#[tokio::test]
async fn started_server_checks_the_host_too() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let db = db::open(&database).await.unwrap();
    let user = users::insert(&db, EMAIL, "Ana", Role::Member, Some("hash"), None).await;
    let token = token(&db, &user.unwrap(), "").await;
    let (_server, address, _) = start_server(&database);

    let accepted = post_mcp(&address, HOST, &token, &initialize());
    assert!(accepted.starts_with("HTTP/1.1 200 "), "{accepted}");
    assert!(accepted.contains(r#""name":"mydrawers""#), "{accepted}");
    let refused = post_mcp(&address, "evil.example:8080", &token, &initialize());
    assert!(refused.starts_with("HTTP/1.1 403 "), "{refused}");
}

#[tokio::test]
async fn duplicate_headers_are_refused_in_any_order() {
    let app = TestApp::new().await;
    let token = token(&app.state.db, &app.user_id, "").await;
    let authorization = format!("Bearer {token}");
    let valid = [
        ("host", HOST),
        ("origin", "http://localhost:8080"),
        ("authorization", &authorization),
    ];
    let status = async |headers: &[(&str, &str)]| {
        let mut request = post();
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(body(&initialize())).unwrap();
        app.send(request).await.status()
    };
    assert_eq!(status(&valid).await, StatusCode::OK);
    for other in [
        ("host", "evil.example"),
        ("origin", "https://evil.example"),
        ("authorization", "Bearer mdr_wrong"),
    ] {
        let last = [&valid[..], &[other]].concat();
        let first = [&[other], &valid[..]].concat();
        for headers in [last, first] {
            assert_eq!(status(&headers).await, StatusCode::BAD_REQUEST, "{other:?}");
        }
    }
}

#[tokio::test]
async fn other_methods_and_large_bodies_are_refused() {
    let app = TestApp::new().await;
    let token = token(&app.state.db, &app.user_id, "").await;
    for method in [Method::GET, Method::DELETE, Method::PUT] {
        let request = Request::builder()
            .method(method)
            .uri("/mcp")
            .header(header::HOST, HOST)
            .header(header::ACCEPT, "text/event-stream")
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        let response = app.send(request.body(Body::empty()).unwrap()).await;
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(response.headers()[header::ALLOW], "POST");
    }
    let large = message(LEGACY, "ping", json!({ "x": "x".repeat(1024 * 1024) }));
    let response = send(&app, &token, &large).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_plain(response, "This request could not be read.").await;
}

async fn assert_plain(response: Response, expected: &str) {
    let content_type = &response.headers()[header::CONTENT_TYPE];
    assert_eq!(content_type, "text/plain; charset=utf-8");
    assert_eq!(text(response).await, expected);
}

#[tokio::test]
async fn errors_are_short_plain_text() {
    let app = TestApp::new().await;
    let request = post().header(header::HOST, HOST).header(header::HOST, HOST);
    let duplicate = app.send(request.body(Body::empty()).unwrap()).await;
    assert_eq!(duplicate.status(), StatusCode::BAD_REQUEST);
    assert_plain(duplicate, "This request could not be read.").await;

    app.state.db.close().await;
    let broken = send(&app, "mdr_x", &initialize()).await;
    assert_eq!(broken.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_plain(broken, "The server had a problem. Please try again.").await;
}

#[tokio::test]
async fn without_the_notes_module_there_is_no_mcp() {
    let mut app = TestApp::new().await;
    let token = token(&app.state.db, &app.user_id, "").await;
    let mut config = common::config(&[]);
    config.modules.clear();
    app.state = AppState {
        config: Arc::new(config),
        ..app.state.clone()
    };
    let response = send(&app, &token, &initialize()).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

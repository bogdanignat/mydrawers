//! Clients that send the body of a request long after its headers, over a real connection.

mod common;

use std::time::Duration;

use common::{
    TestApp,
    mcp::{LEGACY, message, token},
    slow::{self, response},
};
use mydrawers::repo::mcp_tokens;
use rmcp::serde_json::json;
use tokio::{
    io::AsyncWriteExt,
    net::TcpStream,
    time::{Instant, pause},
};

async fn send_headers(test: &TestApp, token: &str, body_length: usize) -> TcpStream {
    let headers = format!(
        "POST /mcp HTTP/1.1\r\nHost: localhost:8080\r\nAuthorization: Bearer {token}\r\n\
         Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n"
    );
    slow::send_headers(test, &headers, body_length).await
}

#[tokio::test]
async fn token_revoked_before_the_body_arrives_runs_no_tool() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let token = token(db, &app.user_id, "notes:write").await;
    let new = json!({ "title": "Late", "content": "text" });
    let call = json!({ "name": "notes_create", "arguments": new });
    let body = message(LEGACY, "tools/call", call).to_string();

    let mut accepted = send_headers(&app, &token, body.len()).await;
    accepted.write_all(body.as_bytes()).await.unwrap();
    let created = response(accepted).await;
    assert!(created.contains(r#""isError":false"#), "{created}");

    let mut refused = send_headers(&app, &token, body.len()).await;
    mcp_tokens::revoke_all(db, &app.user_id).await.unwrap();
    refused.write_all(body.as_bytes()).await.unwrap();
    let refusal = response(refused).await;
    assert!(refusal.contains("token was revoked"), "{refusal}");
    assert_eq!(app.number("SELECT COUNT(*) FROM notes").await, 1);
}

#[tokio::test]
async fn body_that_does_not_arrive_is_given_up() {
    let app = TestApp::new().await;
    let token = token(&app.state.db, &app.user_id, "").await;
    let mut stream = send_headers(&app, &token, 100).await;
    stream.write_all(b"{").await.unwrap();

    // From now on the clock jumps to the next timer whenever there is nothing else to do.
    pause();
    let asked = Instant::now();
    let response = response(stream).await;
    assert!(response.starts_with("HTTP/1.1 408 "), "{response}");
    assert!(response.ends_with("\r\nThis request could not be read."));
    assert!(asked.elapsed() > Duration::from_secs(29));
}

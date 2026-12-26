mod common;

use std::{
    io::{BufRead, BufReader, Lines, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, ChildStdout, Stdio},
};

use common::{
    TestApp,
    mcp::{LEGACY, MODERN, initialize, message, token},
    process::{mydrawers, start_server},
};
use mydrawers::{db, repo::mcp_tokens, repo::users};
use rmcp::serde_json::{Value, from_str, json};
use sqlx::SqlitePool;

struct Process {
    child: Child,
    output: Lines<BufReader<ChildStdout>>,
}

impl Process {
    fn start(database: &Path, token: &str) -> Self {
        let mut child = mydrawers("mcp", "127.0.0.1:0")
            .env("MYDRAWERS_DATABASE_PATH", database)
            .env("MYDRAWERS_TOKEN", token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { child, output }
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, message: &Value) -> Value {
        self.send(message);
        from_str(&self.output.next().unwrap().unwrap()).unwrap()
    }

    /// Closes stdin. Nothing else may have been written to stdout.
    fn finish(mut self) {
        drop(self.child.stdin.take());
        assert_eq!(self.child.wait().unwrap().code(), Some(0));
        assert!(self.output.next().is_none());
    }
}

fn call(tool: &str, arguments: Value) -> Value {
    let params = json!({ "name": tool, "arguments": arguments });
    message(LEGACY, "tools/call", params)
}

async fn new_user(database: &Path) -> (SqlitePool, String) {
    let db = db::open(database).await.unwrap();
    let user = users::insert(
        &db,
        "ana@example.com",
        "Ana",
        users::Role::Member,
        Some("hash"),
        None,
    );
    let user = user.await.unwrap();
    (db, user)
}

#[tokio::test]
async fn works_next_to_the_web_server_until_the_token_is_revoked() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let (db, user) = new_user(&database).await;
    let token = token(&db, &user, "notes:write").await;
    let (mut server, address, _) = start_server(&database);
    let mut process = Process::start(&database, &token);

    let info = process.request(&initialize());
    assert_eq!(info["result"]["protocolVersion"], LEGACY);
    process.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let tools = process.request(&message(LEGACY, "tools/list", json!({})));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 9);
    let new = json!({ "title": "From stdio", "content": "text" });
    let created = process.request(&call("notes_create", new));
    assert_eq!(created["result"]["isError"], false, "{created}");

    let over_http = post(&address, &token, &call("notes_list", json!({})));
    assert!(over_http.starts_with("HTTP/1.1 200 OK"), "{over_http}");
    assert!(over_http.contains("From stdio"), "{over_http}");
    server.kill().unwrap();
    server.wait().unwrap();

    mcp_tokens::revoke_all(&db, &user).await.unwrap();
    for refused in [
        call("notes_list", json!({})),
        message(LEGACY, "tools/list", json!({})),
        message(LEGACY, "resources/list", json!({})),
    ] {
        let response = process.request(&refused);
        let error = response["error"]["message"].as_str().unwrap();
        assert!(error.contains("revoked"), "{response}");
    }
    process.finish();
}

fn post(address: &str, token: &str, message: &Value) -> String {
    let body = message.to_string();
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /mcp HTTP/1.1\r\nHost: localhost:8080\r\nConnection: close\r\n\
         Authorization: Bearer {token}\r\nAccept: application/json, text/event-stream\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[tokio::test]
async fn serves_clients_that_discover_and_stops_at_the_end_of_input() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let (db, user) = new_user(&database).await;
    let token = token(&db, &user, "").await;

    let mut process = Process::start(&database, &token);
    let info = process.request(&message(MODERN, "server/discover", json!({})));
    let versions = info["result"]["supportedVersions"].as_array().unwrap();
    assert!(versions.contains(&json!(MODERN)), "{info}");
    let tools = process.request(&message(MODERN, "tools/list", json!({})));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 4);
    let read = json!({ "name": "notes_list", "arguments": {} });
    let listed = process.request(&message(MODERN, "tools/call", read));
    assert_eq!(
        listed["result"]["structuredContent"],
        json!({ "notes": [] })
    );
    process.finish();

    Process::start(&database, &token).finish();
}

#[tokio::test]
async fn does_not_start_without_a_valid_token() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let refusal = |database: &Path, token: Option<&str>| {
        let mut command = mydrawers("mcp", "127.0.0.1:0");
        command.env("MYDRAWERS_DATABASE_PATH", database);
        if let Some(token) = token {
            command.env("MYDRAWERS_TOKEN", token);
        }
        let output = command.output().unwrap();
        assert!(!output.status.success() && output.stdout.is_empty());
        String::from_utf8(output.stderr).unwrap()
    };
    let missing = refusal(&database, Some("mdr_wrong"));
    assert!(missing.contains("there is no database"), "{missing}");
    assert!(!database.exists());

    new_user(&database).await;
    let unset = refusal(&database, None);
    assert!(unset.contains("MYDRAWERS_TOKEN is not set"), "{unset}");
    let invalid = refusal(&database, Some("mdr_wrong"));
    assert!(invalid.contains("MYDRAWERS_TOKEN is not valid"));
    assert!(!invalid.contains("mdr_wrong"), "{invalid}");
}

#[tokio::test]
async fn does_not_start_without_the_notes_module() {
    let app = TestApp::new().await;
    let token = token(&app.state.db, &app.user_id, "").await;
    let mut config = common::config(&[("MYDRAWERS_TOKEN", &token)]);
    config.modules.clear();
    let error = mydrawers::mcp::stdio::run(config).await.unwrap_err();
    assert!(error.to_string().contains("module"));
}

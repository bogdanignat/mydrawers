mod common;

use std::{io::Write, path::Path, process::Stdio};

use common::{
    mcp::{LEGACY, MODERN, SKILL, initialize, message, token},
    process::{Lines, Process, mydrawers, output, post_mcp, start_server},
};
use mydrawers::{
    auth::bearer,
    db,
    repo::{
        mcp_tokens,
        oauth_tokens::{self, TokenKind},
        users,
    },
    secret::token_hash,
};
use rmcp::serde_json::{Value, from_str, json};
use sqlx::SqlitePool;

struct Client {
    process: Process,
    output: Lines,
}

impl Client {
    fn start(database: &Path, token: &str) -> Self {
        Self::start_with(database, token, &[])
    }

    fn start_with(database: &Path, token: &str, vars: &[(&str, &str)]) -> Self {
        let mut command = mydrawers("mcp", "127.0.0.1:0");
        command
            .env("MYDRAWERS_DATABASE_PATH", database)
            .env("MYDRAWERS_TOKEN", token)
            .envs(vars.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut process = Process(command.spawn().unwrap());
        let output = Lines::of(process.0.stdout.take().unwrap());
        Self { process, output }
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.process.0.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, message: &Value) -> Value {
        self.send(message);
        from_str(&self.output.next().unwrap()).unwrap()
    }

    /// Closes stdin. Nothing else may have been written to stdout.
    fn finish(mut self) {
        drop(self.process.0.stdin.take());
        assert_eq!(self.process.wait().code(), Some(0));
        assert_eq!(self.output.next(), None);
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
    let (server, address, _) = start_server(&database);
    let mut client = Client::start(&database, &token);

    let info = client.request(&initialize());
    assert_eq!(info["result"]["protocolVersion"], LEGACY);
    client.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let tools = client.request(&message(LEGACY, "tools/list", json!({})));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 14);
    let new = json!({ "title": "From stdio", "content": "text" });
    let created = client.request(&call("notes_create", new));
    assert_eq!(created["result"]["isError"], false, "{created}");

    let over_http = post_mcp(
        &address,
        "localhost:8080",
        &token,
        &call("notes_list", json!({})),
    );
    assert!(over_http.starts_with("HTTP/1.1 200 OK"), "{over_http}");
    assert!(over_http.contains("From stdio"), "{over_http}");
    drop(server);

    mcp_tokens::revoke_all(&db, &user).await.unwrap();
    for refused in [
        call("notes_list", json!({})),
        message(LEGACY, "tools/list", json!({})),
        message(LEGACY, "resources/list", json!({})),
        message(LEGACY, "skills/list", json!({})),
        message(LEGACY, "skills/get", json!({ "uri": SKILL })),
        message(LEGACY, "resources/read", json!({ "uri": SKILL })),
    ] {
        let response = client.request(&refused);
        let error = response["error"]["message"].as_str().unwrap();
        assert!(error.contains("revoked"), "{response}");
    }
    client.finish();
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
        let output = output(&mut command);
        assert!(!output.status.success() && output.stdout.is_empty());
        String::from_utf8(output.stderr).unwrap()
    };
    let missing = refusal(&database, Some("mdr_wrong"));
    assert!(missing.contains("there is no database"), "{missing}");
    assert!(!database.exists());

    let (db, _) = new_user(&database).await;
    let unset = refusal(&database, None);
    assert!(unset.contains("MYDRAWERS_TOKEN is not set"), "{unset}");
    let invalid = refusal(&database, Some("mdr_wrong"));
    assert!(invalid.contains("MYDRAWERS_TOKEN is not valid"));
    assert!(!invalid.contains("mdr_wrong"), "{invalid}");

    // A valid OAuth token is only for the HTTP address.
    let access = "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
            VALUES ('app', 'dcr', 'App', '[]', 0);
        INSERT INTO oauth_grants (id, user_id, client_id, client_name, scopes, created_at)
            SELECT 'grant', id, 'app', 'App', 'notes:read', 0 FROM users";
    sqlx::raw_sql(access).execute(&db).await.unwrap();
    let hash = token_hash("mda_valid");
    let kind = TokenKind::Access;
    let inserted = oauth_tokens::insert(&db, hash, "grant", kind, "notes:read", 60).await;
    inserted.unwrap();
    let identity = bearer::identify(&db, "mda_valid").await.unwrap();
    assert!(identity.is_some());
    let oauth = refusal(&database, Some("mda_valid"));
    assert!(oauth.contains("MYDRAWERS_TOKEN is not valid"));
}

#[tokio::test]
async fn works_without_the_notes_module() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let (db, user) = new_user(&database).await;
    let token = token(&db, &user, "notes:write tasks:write").await;
    let modules = [("MYDRAWERS_MODULES", "tasks")];
    let mut client = Client::start_with(&database, &token, &modules);
    let info = client.request(&initialize());
    let capabilities = json!({
        "tools": {}, "resources": {}, "extensions": { "io.modelcontextprotocol/skills": {} },
    });
    assert_eq!(info["result"]["capabilities"], capabilities);
    client.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let tools = client.request(&message(LEGACY, "tools/list", json!({})));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 22);
    // Only over HTTP, where apps connect with OAuth.
    let events = client.request(&message(LEGACY, "events/list", json!({})));
    assert_eq!(events["error"]["code"], -32601, "{events}");
    client.finish();
}

#[tokio::test]
async fn serves_the_skill_with_and_without_initialize() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let (db, user) = new_user(&database).await;
    let token = token(&db, &user, "notes:read").await;
    for (version, first) in [
        (LEGACY, initialize()),
        (MODERN, message(MODERN, "server/discover", json!({}))),
    ] {
        let mut client = Client::start(&database, &token);
        let info = client.request(&first);
        let capabilities = &info["result"]["capabilities"];
        assert!(capabilities["tools"].is_object(), "{info}");
        assert!(capabilities["resources"].is_object(), "{info}");
        for extension in ["skills", "ui"] {
            let extension = format!("io.modelcontextprotocol/{extension}");
            assert!(capabilities["extensions"][extension].is_object(), "{info}");
        }
        if version == LEGACY {
            client.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        }
        let listed = client.request(&message(version, "skills/list", json!({})));
        assert_eq!(listed["result"]["skills"][0]["uri"], SKILL, "{listed}");
        for method in ["skills/get", "resources/read"] {
            let found = client.request(&message(version, method, json!({ "uri": SKILL })));
            assert!(found["result"].is_object(), "{method}: {found}");
        }
        client.finish();
    }
}

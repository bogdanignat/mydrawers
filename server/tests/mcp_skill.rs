//! The skill for the memory, as the clients find and check it.

mod common;

use axum::http::{StatusCode, header};
use common::{
    TestApp,
    mcp::{Client, LEGACY, MODERN, SKILL, body, initialize, message, post, token},
};
use mydrawers::repo::mcp_tokens;
use rmcp::serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const FILE: &str = include_str!("../skills/memory/SKILL.md");

/// The fields of the file, read without the code of the server.
fn frontmatter() -> Value {
    let lines = FILE.lines().skip(1).take_while(|line| *line != "---");
    let fields = lines.map(|line| {
        let (key, value) = line.split_once(": ").unwrap();
        (key.to_owned(), json!(value))
    });
    Value::Object(fields.collect::<Map<_, _>>())
}

#[tokio::test]
async fn the_skill_is_listed_and_read_as_it_is_in_the_file() {
    let app = TestApp::new().await;
    let token = token(&app.state.db, &app.user_id, "notes:read").await;
    let hash = Sha256::digest(FILE);
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let skill = json!({
        "uri": SKILL,
        "frontmatter": frontmatter(),
        "resources": [{ "uri": SKILL, "digest": format!("sha256:{hash}"), "size": FILE.len() }],
    });
    let legacy = Client::with_token(&app, &token);
    let modern = Client::with_token(&app, &token).modern();
    for client in [&legacy, &modern] {
        let listed = client.request("skills/list", json!({})).await;
        assert_eq!(listed["result"]["skills"], json!([skill]), "{listed}");
        let found = client.request("skills/get", json!({ "uri": SKILL })).await;
        assert_eq!(found["result"]["skill"], skill, "{found}");
        let read = client.request("resources/read", json!({ "uri": SKILL }));
        let read = read.await;
        let contents = json!([{ "uri": SKILL, "mimeType": "text/markdown", "text": FILE }]);
        assert_eq!(read["result"]["contents"], contents, "{read}");

        for unknown in ["skill://other/SKILL.md", "skill://memory/other.md"] {
            let found = client.request("skills/get", json!({ "uri": unknown }));
            assert_eq!(found.await["error"]["code"], -32602, "{unknown}");
            let read = client.request("resources/read", json!({ "uri": unknown }));
            assert!(read.await["error"].is_object(), "{unknown}");
        }
    }
    for (method, params) in [
        ("skills/list", json!({})),
        ("skills/get", json!({ "uri": SKILL })),
        ("resources/read", json!({ "uri": SKILL })),
    ] {
        let answer = modern.request(method, params).await;
        let result = &answer["result"];
        assert_eq!(result["resultType"], "complete", "{answer}");
        assert!(result["ttlMs"].is_u64(), "{answer}");
        assert_eq!(result["cacheScope"], "private", "{answer}");
    }
}

#[tokio::test]
async fn a_token_without_access_or_revoked_is_refused() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "tasks")]).await;
    let db = &app.state.db;
    let requests = [
        ("skills/list", json!({})),
        ("skills/get", json!({ "uri": SKILL })),
        ("resources/read", json!({ "uri": SKILL })),
    ];
    // The first token was made while the module was enabled.
    for scopes in ["notes:write", ""] {
        let token = token(db, &app.user_id, scopes).await;
        for client in [
            Client::with_token(&app, &token),
            Client::with_token(&app, &token).modern(),
        ] {
            for (method, params) in &requests {
                let answer = client.request(method, params.clone()).await;
                let refusal = answer["error"]["message"].as_str().unwrap();
                assert!(refusal.contains("no access to anything"), "{answer}");
            }
        }
    }

    let token = token(db, &app.user_id, "tasks:read").await;
    let client = Client::with_token(&app, &token);
    for (method, params) in &requests {
        let answer = client.request(method, params.clone()).await;
        assert!(answer["result"].is_object(), "{method}: {answer}");
    }
    mcp_tokens::revoke_all(db, &app.user_id).await.unwrap();
    for (method, params) in requests {
        let request = post()
            .header(header::HOST, "localhost:8080")
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        let message = message(LEGACY, method, params);
        let response = app.send(request.body(body(&message)).unwrap()).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{method}");
    }
}

#[tokio::test]
async fn every_combination_of_modules_announces_all_it_has() {
    for (modules, has_pages, has_events) in [
        ("notes", true, false),
        ("tasks", false, true),
        ("drawers", true, true),
        ("notes,tasks,drawers", true, true),
    ] {
        let app = TestApp::with(&[("MYDRAWERS_MODULES", modules)]).await;
        let token = token(&app.state.db, &app.user_id, "notes:read").await;
        let legacy = Client::with_token(&app, &token);
        let modern = Client::with_token(&app, &token).modern();
        let versions = json!({ "supportedVersions": [MODERN] });
        for info in [
            legacy
                .request("initialize", initialize()["params"].clone())
                .await,
            modern.request("server/discover", versions).await,
        ] {
            let capabilities = &info["result"]["capabilities"];
            assert!(capabilities["tools"].is_object(), "{info}");
            assert!(capabilities["resources"].is_object(), "{info}");
            assert_eq!(capabilities["events"].is_object(), has_events, "{info}");
            let extensions = &capabilities["extensions"];
            assert_eq!(extensions["io.modelcontextprotocol/skills"], json!({}));
            let pages = &extensions["io.modelcontextprotocol/ui"]["mimeTypes"];
            assert_eq!(pages.is_array(), has_pages, "{info}");
            let instructions = info["result"]["instructions"].as_str().unwrap();
            assert!(instructions.starts_with("# Memory"), "{info}");
        }
    }
}

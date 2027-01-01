//! The skill for the memory, as the clients find and check it.

mod common;

use common::{
    TestApp,
    mcp::{Client, SKILL, initialize, token},
};
use rmcp::serde_json::json;
use sha2::{Digest, Sha256};

#[tokio::test]
async fn the_skill_has_the_digest_and_the_size_of_what_is_read() {
    let app = TestApp::new().await;
    let token = token(&app.state.db, &app.user_id, "notes:read").await;
    let client = Client::with_token(&app, &token);
    let params = initialize()["params"].clone();
    let info = client.request("initialize", params).await;
    let extensions = &info["result"]["capabilities"]["extensions"];
    for extension in ["skills", "ui"] {
        let extension = format!("io.modelcontextprotocol/{extension}");
        assert!(extensions[extension].is_object(), "{info}");
    }

    let read = client.request("resources/read", json!({ "uri": SKILL }));
    let read = read.await;
    let text = read["result"]["contents"][0]["text"].as_str().unwrap();
    let hash = Sha256::digest(text);
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let file = json!({ "uri": SKILL, "digest": format!("sha256:{hash}"), "size": text.len() });
    let listed = client.request("skills/list", json!({})).await;
    let skill = &listed["result"]["skills"][0];
    assert_eq!(skill["resources"], json!([file]), "{listed}");
    let found = client.request("skills/get", json!({ "uri": SKILL })).await;
    assert_eq!(&found["result"]["skill"], skill, "{found}");
    let unknown = client.request("skills/get", json!({ "uri": "skill://other/SKILL.md" }));
    assert_eq!(unknown.await["error"]["code"], -32602);
}

#[tokio::test]
async fn a_token_without_access_is_refused() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "tasks")]).await;
    // The first token was made while the module was enabled.
    for scopes in ["notes:write", ""] {
        let token = token(&app.state.db, &app.user_id, scopes).await;
        let client = Client::with_token(&app, &token);
        for (method, params) in [
            ("skills/list", json!({})),
            ("skills/get", json!({ "uri": SKILL })),
            ("resources/read", json!({ "uri": SKILL })),
        ] {
            let answer = client.request(method, params).await;
            let refusal = answer["error"]["message"].as_str().unwrap();
            assert!(refusal.contains("no access to anything"), "{answer}");
        }
    }
}

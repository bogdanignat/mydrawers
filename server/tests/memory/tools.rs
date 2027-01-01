use axum::http::{StatusCode, header};
use mydrawers::{
    memory::{
        model::Visibility::{Private, Shared},
        service,
    },
    repo::mcp_tokens,
};
use rmcp::serde_json::{Value, json};

use crate::{
    common::{
        TestApp,
        family::Family,
        mcp::{Client, LEGACY, TOKEN_NAME, body, message, post, token},
    },
    save_one, state, text,
};

/// Saves one memory and returns it.
async fn save(client: &Client<'_>, memory: Value) -> Value {
    let arguments = json!({ "memories": [memory] });
    client.ok("memory_save", arguments).await["memories"][0].clone()
}

/// The texts that `memory_list` returns, in their order.
async fn texts(client: &Client<'_>, arguments: Value) -> Vec<String> {
    let page = client.ok("memory_list", arguments).await;
    let memories = page["memories"].as_array().unwrap().iter();
    let texts = memories.map(|memory| memory["text"].as_str().unwrap().to_owned());
    texts.collect()
}

#[tokio::test]
async fn memories_go_through_the_tools() {
    let family = Family::new().await;
    let maria = Client::new(&family.app, &family.admin, "notes:write").await;
    let ion = Client::new(&family.app, &family.member, "tasks:write").await;

    let secret = json!({ "text": "Ion likes short answers" });
    let secret = save(&ion, secret).await;
    assert_eq!(secret["visibility"], "private");
    assert_eq!(secret["topic"], "");
    let nuts = json!({ "text": "No nuts", "topic": "Food", "visibility": "shared" });
    let nuts = save(&ion, nuts.clone()).await;
    let id = &nuts["id"];
    assert_eq!(nuts["already_existed"], false);

    assert_eq!(texts(&maria, json!({})).await, ["No nuts"]);
    let both = ["No nuts", "Ion likes short answers"];
    assert_eq!(texts(&ion, json!({})).await, both);
    for (visibility, expected) in [("shared", &both[..1]), ("private", &both[1..])] {
        let arguments = json!({ "visibility": visibility });
        assert_eq!(texts(&ion, arguments).await, expected, "{visibility}");
    }
    let first = ion.ok("memory_list", json!({ "limit": 1 })).await;
    assert_eq!(first["has_more"], true);

    let change = json!({ "id": id, "expected_version": 1, "text": "No peanuts" });
    let updated = maria.ok("memory_update", change.clone()).await;
    assert_eq!(updated, json!({ "id": id, "version": 2 }));
    let page = ion.ok("memory_list", json!({ "query": "peanuts" })).await;
    let updated_at = &page["memories"][0]["updated_at"];
    assert!(updated_at.as_str().unwrap().ends_with('Z'), "{page}");
    let expected = json!({
        "id": id, "text": "No peanuts", "topic": "Food", "visibility": "shared",
        "owned_by_you": true, "owner_name": "Ion", "changed_by": TOKEN_NAME, "version": 2,
        "is_current": true, "updated_at": updated_at,
    });
    assert_eq!(page, json!({ "memories": [expected], "has_more": false }));
    let seen = maria.ok("memory_list", json!({})).await;
    assert_eq!(seen["memories"][0]["owned_by_you"], false);

    let before = state(&family).await;
    let conflict = ion.refused("memory_update", change).await;
    assert!(conflict.contains("current version is 2"), "{conflict}");
    assert!(conflict.contains("memory_list"), "{conflict}");
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn the_access_rules_hold_through_the_tools() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let shared = save_one(db, owner, None, "Common", Shared).await;
    let private = save_one(db, owner, None, "Secret", Private).await;
    let (shared, private) = (shared.unwrap().id, private.unwrap().id);
    let ion = Client::new(&family.app, &family.member, "notes:write").await;

    let before = state(&family).await;
    for (id, reason) in [(shared, "Only an admin"), (private, "does not exist")] {
        let unshare = json!({ "id": id, "expected_version": 1, "visibility": "private" });
        for (tool, arguments) in [
            ("memory_update", unshare),
            ("memory_delete", json!({ "id": id, "expected_version": 1 })),
        ] {
            let message = ion.refused(tool, arguments).await;
            assert!(message.contains(reason), "{tool}: {message}");
        }
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_token_that_only_reads_notes_can_use_every_tool() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "notes:read").await;
    let saved = save(&client, json!({ "text": "Fact" })).await;
    let id = &saved["id"];
    let change = json!({ "id": id, "expected_version": 1, "text": "New fact" });
    client.ok("memory_update", change).await;
    assert_eq!(texts(&client, json!({})).await, ["New fact"]);
    let delete = json!({ "id": id, "expected_version": 2 });
    client.ok("memory_delete", delete).await;
    assert!(texts(&client, json!({})).await.is_empty());
}

#[tokio::test]
async fn a_token_without_access_to_an_enabled_module_is_refused() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "tasks")]).await;
    // The first token was made while the module was enabled.
    for scopes in ["notes:write", ""] {
        let token = token(&app.state.db, &app.user_id, scopes).await;
        let client = Client::with_token(&app, &token);
        assert!(client.tool_names().await.is_empty(), "{scopes}");
        for (tool, arguments) in [
            ("memory_start", json!({})),
            ("memory_list", json!({})),
            ("memory_save", json!({ "memories": [{ "text": "Fact" }] })),
        ] {
            let message = client.refused(tool, arguments).await;
            assert!(message.contains("no access to anything"), "{message}");
        }
    }
    assert_eq!(app.number("SELECT COUNT(*) FROM memories").await, 0);
    let token = token(&app.state.db, &app.user_id, "tasks:read").await;
    let client = Client::with_token(&app, &token);
    client.ok("memory_list", json!({})).await;
}

#[tokio::test]
async fn a_revoked_token_is_refused() {
    let family = Family::new().await;
    let (db, user_id) = (family.db(), &family.owner.user.id);
    let token = token(db, user_id, "notes:write").await;
    let save = json!({ "name": "memory_save", "arguments": { "memories": [{ "text": "Fact" }] } });
    let save = message(LEGACY, "tools/call", save);
    let status = async || {
        let request = post()
            .header(header::HOST, "localhost:8080")
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        let response = family.app.send(request.body(body(&save)).unwrap()).await;
        response.status()
    };
    assert_eq!(status().await, StatusCode::OK);
    let before = state(&family).await;
    mcp_tokens::revoke_all(db, user_id).await.unwrap();
    assert_eq!(status().await, StatusCode::UNAUTHORIZED);
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn invalid_input_is_refused() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "notes:write").await;
    let saved = save(&client, json!({ "text": "Fact" })).await;
    let id = &saved["id"];
    let before = state(&family).await;
    let unknown = "unknown field `owner`";
    for (tool, arguments, reason) in [
        ("memory_list", json!({ "owner": "x" }), unknown),
        (
            "memory_save",
            json!({ "memories": [{ "text": "x", "owner": "x" }] }),
            unknown,
        ),
        (
            "memory_update",
            json!({ "id": id, "expected_version": 1, "text": "x", "owner": "x" }),
            unknown,
        ),
        (
            "memory_delete",
            json!({ "id": id, "expected_version": 1, "owner": "x" }),
            unknown,
        ),
        (
            "memory_delete",
            json!({ "id": id }),
            "missing field `expected_version`",
        ),
        (
            "memory_save",
            json!({ "text": "x" }),
            "unknown field `text`",
        ),
        ("memory_save", json!({ "memories": [] }), "between 1 and 20"),
        (
            "memory_list",
            json!({ "history_of": id, "query": "Fact" }),
            "cannot be used together",
        ),
        (
            "memory_list",
            json!({ "history_of": id, "visibility": "private" }),
            "cannot be used together",
        ),
        (
            "memory_list",
            json!({ "visibility": "all" }),
            "unknown variant",
        ),
        (
            "memory_save",
            json!({ "memories": [{ "text": "Good" }, { "text": "two\nlines" }] }),
            "memories[1]: The text must have between 1 and 300 characters, on one line. Nothing in \
             this call was saved.",
        ),
    ] {
        let message = client.refused(tool, arguments).await;
        assert!(message.contains(reason), "{tool}: {message}");
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_batch_and_a_history_go_through_the_tools() {
    let family = Family::new().await;
    let ion = Client::new(&family.app, &family.member, "notes:read").await;
    let ana = Client::new(&family.app, &family.owner, "notes:read").await;
    let batch = json!({ "memories": [
        { "text": "No nuts", "visibility": "shared" },
        { "text": "Short answers" },
        { "text": "no NUTS", "visibility": "shared" },
    ] });
    let saved = ion.ok("memory_save", batch).await;
    let memories = saved["memories"].as_array().unwrap();
    let existed = memories.iter().map(|memory| &memory["already_existed"]);
    assert_eq!(existed.collect::<Vec<_>>(), [false, false, true]);
    let id = &saved["memories"][0]["id"];
    assert_eq!(&saved["memories"][2]["id"], id);

    let change = json!({ "id": id, "expected_version": 1, "text": "No peanuts" });
    ana.ok("memory_update", change).await;
    let history = ion.ok("memory_list", json!({ "history_of": id })).await;
    let versions = history["memories"].as_array().unwrap().iter();
    let versions = versions.map(|one| json!([one["version"], one["is_current"], one["text"]]));
    let expected = [json!([2, true, "No peanuts"]), json!([1, false, "No nuts"])];
    assert_eq!(versions.collect::<Vec<_>>(), expected);
    let refused = ana
        .refused("memory_list", json!({ "history_of": id }))
        .await;
    assert!(refused.contains("only its owner"), "{refused}");
}

#[tokio::test]
async fn an_email_address_in_a_name_is_never_sent() {
    for (rename, label, owner_name, changed_by) in [
        // As for an account from Google without a name.
        (
            "UPDATE users SET name = email WHERE name = 'Ana'",
            "ana@example.com",
            "ana",
            "ana",
        ),
        (
            "UPDATE users SET name = 'Ana <' || email || '>' WHERE name = 'Ana'",
            "Assistant ana@example.com",
            "Ana ana",
            "Assistant ana",
        ),
    ] {
        let family = Family::new().await;
        family.app.execute(rename).await;
        let mut owner = family.owner.clone();
        owner.label = label.to_owned();
        let id = save_one(family.db(), &owner, None, "Common", Shared).await;
        let id = id.unwrap().id;
        let changed = service::update(family.db(), &owner, &id, 1, text("Common fact")).await;
        assert_eq!(changed.unwrap(), 2);

        let ana = Client::new(&family.app, &family.owner, "notes:read").await;
        let ion = Client::new(&family.app, &family.member, "notes:read").await;
        let same = json!({ "memories": [{ "text": "Common fact", "visibility": "shared" }] });
        for (client, tool, arguments) in [
            (&ion, "memory_list", json!({})),
            (&ion, "memory_save", same),
            (&ana, "memory_list", json!({ "history_of": id })),
        ] {
            let result = client.ok(tool, arguments).await;
            for memory in result["memories"].as_array().unwrap() {
                assert_eq!(memory["owner_name"], owner_name, "{tool}");
                assert_eq!(memory["changed_by"], changed_by, "{tool}");
            }
            assert!(!result.to_string().contains("@example.com"), "{result}");
        }
    }
}

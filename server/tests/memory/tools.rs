use axum::http::{StatusCode, header};
use mydrawers::{
    auth::{mcp_token, scopes::Scopes},
    memory::model::Visibility::{Private, Shared},
    memory::service,
};
use rmcp::serde_json::{Value, json};

use crate::{
    common::{
        TestApp,
        family::Family,
        mcp::{Client, LEGACY, TOKEN_NAME, body, message, post, token},
    },
    state,
};

const TOOLS: [&str; 4] = [
    "memory_delete",
    "memory_list",
    "memory_save",
    "memory_update",
];

fn of_memory(names: Vec<String>) -> Vec<String> {
    let names = names.into_iter();
    names.filter(|name| name.starts_with("memory_")).collect()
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
    let secret = ion.ok("memory_save", secret).await;
    assert_eq!(secret["visibility"], "private");
    assert_eq!(secret["topic"], "");
    let nuts = json!({ "text": "No nuts", "topic": "Food", "visibility": "shared" });
    let nuts = ion.ok("memory_save", nuts).await;
    let id = &nuts["id"];

    assert_eq!(texts(&maria, json!({})).await, ["No nuts"]);
    let both = ["No nuts", "Ion likes short answers"];
    assert_eq!(texts(&ion, json!({})).await, both);
    for (arguments, expected) in [
        (json!({ "query": "FOOD nuts" }), &both[..1]),
        (json!({ "query": "short" }), &both[1..]),
        (json!({ "visibility": "shared" }), &both[..1]),
        (json!({ "visibility": "private" }), &both[1..]),
        (json!({ "query": "nuts", "visibility": "private" }), &[]),
    ] {
        assert_eq!(
            texts(&ion, arguments.clone()).await,
            expected,
            "{arguments}"
        );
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
        "updated_at": updated_at,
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

/// All test tokens have the same name, so the memory is first saved as from the web UI.
#[tokio::test]
async fn an_update_records_who_made_it() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let saved = service::save(db, owner, None, "No nuts", Shared).await;
    let id = saved.unwrap().id;
    let ion = Client::new(&family.app, &family.member, "notes:read").await;
    let changed_by = async || {
        let page = ion.ok("memory_list", json!({})).await;
        page["memories"][0]["changed_by"].clone()
    };
    assert_eq!(changed_by().await, "Ana");
    let change = json!({ "id": id, "expected_version": 1, "topic": "Food" });
    ion.ok("memory_update", change).await;
    assert_eq!(changed_by().await, TOKEN_NAME);
    let page = service::list(db, owner, "", None, None).await.unwrap();
    let last_actor = &page.memories[0].last_actor;
    assert_eq!(last_actor.user_id, family.member.user.id);
}

#[tokio::test]
async fn only_an_admin_takes_a_shared_memory_away() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let ana = Client::new(&family.app, owner, "notes:write").await;
    let ion = Client::new(&family.app, &family.member, "notes:write").await;
    let maria = Client::new(&family.app, &family.admin, "notes:write").await;
    let hidden = service::save(db, owner, None, "Hidden", Shared).await;
    let deleted = service::save(db, owner, None, "Deleted", Shared).await;
    let (hidden, deleted) = (hidden.unwrap().id, deleted.unwrap().id);
    let unshare = json!({ "id": hidden, "expected_version": 1, "visibility": "private" });
    let delete = json!({ "id": deleted });

    let before = state(&family).await;
    for client in [&ana, &ion] {
        for (tool, arguments) in [("memory_update", &unshare), ("memory_delete", &delete)] {
            let message = client.refused(tool, arguments.clone()).await;
            assert!(message.contains("Only an admin"), "{tool}: {message}");
        }
    }
    assert_eq!(state(&family).await, before);

    let updated = maria.ok("memory_update", unshare).await;
    assert_eq!(updated, json!({ "id": hidden, "version": 2 }));
    let gone = maria.ok("memory_delete", delete).await;
    assert_eq!(gone, json!({ "id": deleted, "deleted": true }));
    assert_eq!(texts(&ana, json!({})).await, ["Hidden"]);
    assert!(texts(&maria, json!({})).await.is_empty());
}

#[tokio::test]
async fn private_memories_of_others_do_not_exist() {
    let family = Family::new().await;
    let saved = service::save(family.db(), &family.owner, None, "Secret", Private).await;
    let id = saved.unwrap().id;
    let before = state(&family).await;
    for actor in [&family.member, &family.admin] {
        let client = Client::new(&family.app, actor, "notes:write").await;
        assert!(texts(&client, json!({})).await.is_empty());
        for (tool, arguments) in [
            // A wrong version must not reveal that the memory exists.
            (
                "memory_update",
                json!({ "id": id, "expected_version": 9, "text": "x" }),
            ),
            ("memory_delete", json!({ "id": id })),
        ] {
            let message = client.refused(tool, arguments).await;
            assert!(message.contains("does not exist"), "{tool}: {message}");
        }
    }
    assert_eq!(state(&family).await, before);
    let ana = Client::new(&family.app, &family.owner, "notes:write").await;
    ana.ok("memory_delete", json!({ "id": id })).await;
    assert_eq!(state(&family).await, "");
}

#[tokio::test]
async fn a_token_that_only_reads_notes_can_use_every_tool() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "notes:read").await;
    assert_eq!(of_memory(client.tool_names().await), TOOLS);
    let saved = client.ok("memory_save", json!({ "text": "Fact" })).await;
    let id = &saved["id"];
    let change = json!({ "id": id, "expected_version": 1, "text": "New fact" });
    client.ok("memory_update", change).await;
    assert_eq!(texts(&client, json!({})).await, ["New fact"]);
    client.ok("memory_delete", json!({ "id": id })).await;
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
            ("memory_list", json!({})),
            ("memory_save", json!({ "text": "Fact" })),
        ] {
            let message = client.refused(tool, arguments).await;
            assert!(message.contains("no access to anything"), "{message}");
        }
    }
    assert_eq!(app.number("SELECT COUNT(*) FROM memories").await, 0);
    let token = token(&app.state.db, &app.user_id, "tasks:read").await;
    let client = Client::with_token(&app, &token);
    assert_eq!(of_memory(client.tool_names().await), TOOLS);
}

#[tokio::test]
async fn a_token_that_is_not_valid_is_refused() {
    let family = Family::new().await;
    let (db, user_id) = (family.db(), &family.owner.user.id);
    let scopes = Scopes::parse("notes:write").unwrap();
    let created = mcp_token::create(db, user_id, "Phone", &scopes, None).await;
    let (id, token) = created.unwrap();
    let save = json!({ "name": "memory_save", "arguments": { "text": "Fact" } });
    let save = message(LEGACY, "tools/call", save);
    let status = async |token: &str| {
        let request = post()
            .header(header::HOST, "localhost:8080")
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        let response = family.app.send(request.body(body(&save)).unwrap()).await;
        response.status()
    };
    assert_eq!(status(token.expose()).await, StatusCode::OK);
    let before = state(&family).await;
    assert!(mcp_token::revoke(db, user_id, &id).await.unwrap());
    for token in [token.expose(), "mdr_wrong"] {
        assert_eq!(status(token).await, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn clients_know_what_each_tool_does() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "notes:read").await;
    let response = client.request("tools/list", json!({})).await;
    let tools = response["result"]["tools"].as_array().unwrap();
    for (name, read_only, destructive) in [
        ("memory_list", true, false),
        ("memory_save", false, false),
        ("memory_update", false, true),
        ("memory_delete", false, true),
    ] {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        let hints = &tool["annotations"];
        assert_eq!(hints["readOnlyHint"], read_only, "{name}");
        assert_eq!(hints["destructiveHint"], destructive, "{name}");
    }
}

#[tokio::test]
async fn invalid_input_is_refused() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "notes:write").await;
    let saved = client.ok("memory_save", json!({ "text": "Fact" })).await;
    let id = &saved["id"];
    let before = state(&family).await;
    let unknown = "unknown field `owner`";
    for (tool, arguments, reason) in [
        ("memory_list", json!({ "owner": "x" }), unknown),
        ("memory_save", json!({ "text": "x", "owner": "x" }), unknown),
        (
            "memory_update",
            json!({ "id": id, "expected_version": 1, "text": "x", "owner": "x" }),
            unknown,
        ),
        ("memory_delete", json!({ "id": id, "owner": "x" }), unknown),
        (
            "memory_list",
            json!({ "query": "x".repeat(201) }),
            "at most 200 characters",
        ),
        (
            "memory_list",
            json!({ "visibility": "all" }),
            "unknown variant",
        ),
        (
            "memory_save",
            json!({ "text": "two\nlines" }),
            "on one line",
        ),
    ] {
        let message = client.refused(tool, arguments).await;
        assert!(message.contains(reason), "{tool}: {message}");
    }
    assert_eq!(state(&family).await, before);
}

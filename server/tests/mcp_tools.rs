mod common;

use std::{fs, fs::File, sync::Mutex};

use common::{
    family::Family,
    mcp::{Client, TOKEN_NAME},
};
use mydrawers::notes::{
    model::{ActorKind, Visibility::Private, Visibility::Shared},
    service, trash,
};
use rmcp::serde_json::{Value, json};

const READ_TOOLS: [&str; 4] = ["folders_list", "notes_list", "notes_read", "notes_search"];

fn titles(list: &Value) -> Vec<&str> {
    let notes = list["notes"].as_array().unwrap().iter();
    notes.map(|note| note["title"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn every_tool_is_fully_described() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "notes:write").await;
    let response = client.request("tools/list", json!({})).await;
    let tools = response["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 9);
    for tool in tools {
        assert!(tool["title"].is_string() && tool["description"].is_string());
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        let hints = &tool["annotations"];
        let name = tool["name"].as_str().unwrap();
        // The text of a note is not structured.
        let structured = name != "notes_read";
        assert_eq!(tool["outputSchema"].is_object(), structured, "{name}");
        assert_eq!(hints["readOnlyHint"], READ_TOOLS.contains(&name), "{name}");
        let destructive = ["notes_update", "notes_trash"].contains(&name);
        assert_eq!(hints["destructiveHint"], destructive, "{name}");
        let idempotent = READ_TOOLS.contains(&name) || name == "notes_update";
        assert_eq!(hints["idempotentHint"], idempotent, "{name}");
        assert_eq!(hints["openWorldHint"], false);
    }
    let input = |name: &str, field: &str| {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        tool["inputSchema"]["properties"][field].clone()
    };
    assert_eq!(input("notes_list", "show")["default"], "all");
    let visibility = input("notes_create", "visibility");
    assert_eq!(visibility["enum"], json!(["private", "shared"]));
    assert_eq!(visibility["default"], "private");
}

#[tokio::test]
async fn read_only_token_neither_sees_nor_calls_the_writing_tools() {
    let family = Family::new().await;
    let note = family.note("Plan", "text", Private).await;
    let id = &note.info.id;
    let client = Client::new(&family.app, &family.owner, "notes:read").await;
    let modern = Client::new(&family.app, &family.owner, "notes:read").await;
    assert_eq!(client.tool_names().await, READ_TOOLS);
    assert_eq!(modern.modern().tool_names().await, READ_TOOLS);

    for (tool, arguments) in [
        ("folders_create", json!({ "name": "Work" })),
        ("notes_create", json!({ "title": "a", "content": "b" })),
        (
            "notes_update",
            json!({ "id": id, "expected_version": 1, "title": "x" }),
        ),
        ("notes_append", json!({ "id": id, "text": "x" })),
        ("notes_trash", json!({ "id": id })),
    ] {
        let message = client.refused(tool, arguments).await;
        assert!(message.contains("can only read"), "{tool}: {message}");
    }
    let (read, _) = client.read(json!({ "id": id })).await;
    assert_eq!(
        (&read["version"], &read["editable"]),
        (&json!(1), &json!(false))
    );
    let listed = client.ok("notes_list", json!({})).await;
    assert_eq!(titles(&listed), ["Plan"]);
    assert_eq!(
        client.ok("folders_list", json!({})).await,
        json!({ "folders": [] })
    );
}

#[tokio::test]
async fn note_goes_through_all_tools() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "notes:read notes:write").await;

    let work = client.ok("folders_create", json!({ "name": "Work" })).await;
    let parent = json!({ "name": "Plans", "parent_id": work["id"] });
    let plans = client.ok("folders_create", parent).await;
    assert_eq!(plans["parent_id"], work["id"]);
    let folders = client.ok("folders_list", json!({})).await;
    assert_eq!(folders["folders"], json!([plans, work]));

    let new = json!({
        "title": "Trip", "content": "Pack the bag", "folder_id": plans["id"], "tags": ["Travel"]
    });
    let note = client.ok("notes_create", new).await;
    let id = &note["id"];
    assert_eq!(note["visibility"], "private");
    assert_eq!(note["tags"], json!(["travel"]));
    assert_eq!(note["folder_id"], plans["id"]);
    let stored = service::read(family.db(), &family.owner, id.as_str().unwrap()).await;
    let last_actor = stored.unwrap().info.last_actor;
    assert_eq!(last_actor.kind, ActorKind::Mcp);
    assert_eq!(last_actor.label, TOKEN_NAME);

    let appended = json!({ "id": id, "text": "Buy tickets" });
    assert_eq!(client.ok("notes_append", appended).await["version"], 2);
    let replaced = json!({
        "id": id, "expected_version": 2, "old_text": "the bag", "new_text": "two bags"
    });
    assert_eq!(client.ok("notes_update", replaced).await["version"], 3);
    let (metadata, text) = client.read(json!({ "id": id })).await;
    assert_eq!(text, "Pack two bags\nBuy tickets");
    assert_eq!(metadata["owner"], "Ana");
    assert_eq!(metadata["owned_by_you"], true);
    assert_eq!(metadata["editable"], true);
    assert_eq!(metadata["truncated"], false);
    assert!(!metadata.to_string().contains("tickets"));

    let found = client
        .ok("notes_search", json!({ "query": "ticket" }))
        .await;
    assert_eq!(found["notes"][0]["id"], *id);
    assert_eq!(
        found["notes"][0]["snippet"],
        "Pack two bags\nBuy **tickets**"
    );

    let trashed = client.ok("notes_trash", json!({ "id": id })).await;
    assert!(trashed["message"].as_str().unwrap().contains("restore"));
    assert_eq!(
        client.ok("notes_list", json!({})).await,
        json!({ "notes": [] })
    );
    let trash = trash::list(family.db(), &family.owner).await.unwrap();
    assert_eq!(trash.len(), 1);
}

#[tokio::test]
async fn private_notes_of_others_do_not_exist() {
    let family = Family::new().await;
    let private = family.note("Secret plan", "secret text", Private).await;
    let shared = family.note("Shared plan", "shared text", Shared).await;
    let id = &private.info.id;
    for actor in [&family.member, &family.admin] {
        let client = Client::new(&family.app, actor, "notes:write").await;
        let listed = client.ok("notes_list", json!({})).await;
        assert_eq!(titles(&listed), ["Shared plan"]);
        let found = client.ok("notes_search", json!({ "query": "plan" })).await;
        assert_eq!(titles(&found), ["Shared plan"]);
        for note in [&listed["notes"][0], &found["notes"][0]] {
            assert_eq!(note["owner"], "Ana");
            assert_eq!(note["owned_by_you"], false);
        }
        for (tool, arguments) in [
            ("notes_read", json!({ "id": id })),
            ("notes_append", json!({ "id": id, "text": "x" })),
            (
                "notes_update",
                json!({ "id": id, "expected_version": 9, "title": "x" }),
            ),
            ("notes_trash", json!({ "id": id })),
        ] {
            let message = client.refused(tool, arguments).await;
            assert!(message.contains("does not exist"), "{tool}: {message}");
        }

        let listed = client.request("resources/list", json!({})).await;
        let resources = listed["result"]["resources"].as_array().unwrap();
        // The other one is the page that shows notes.
        assert_eq!(resources.len(), 2);
        let uri = format!("note://{}", shared.info.id);
        assert_eq!(resources[0]["uri"], uri);
        let read = client.request("resources/read", json!({ "uri": uri }));
        let contents = &read.await["result"]["contents"][0];
        assert_eq!(contents["text"], "shared text");
        assert_eq!(contents["mimeType"], "text/markdown");
        for uri in [format!("note://{id}"), format!("file://{id}"), id.clone()] {
            let refused = client.request("resources/read", json!({ "uri": uri }));
            assert_eq!(refused.await["error"]["code"], -32002);
        }
    }
    let member = Client::new(&family.app, &family.member, "notes:write").await;
    let refused = member.refused("notes_trash", json!({ "id": shared.info.id }));
    assert!(refused.await.contains("Only the owner"));
}

#[tokio::test]
async fn folder_of_a_shared_note_is_told_only_to_its_owner() {
    let family = Family::new().await;
    let owner = Client::new(&family.app, &family.owner, "notes:write").await;
    let folder = owner.ok("folders_create", json!({ "name": "Work" })).await;
    let new = json!({
        "title": "Plan", "content": "", "folder_id": folder["id"], "visibility": "shared"
    });
    let note = owner.ok("notes_create", new).await;
    assert_eq!(note["visibility"], "shared");
    let id = json!({ "id": note["id"] });
    let (read, _) = owner.read(id.clone()).await;
    assert_eq!(read["folder_id"], folder["id"]);

    let member = Client::new(&family.app, &family.member, "notes:write").await;
    let (read, _) = member.read(id).await;
    assert!(read.get("folder_id").is_none());
    assert_eq!(read["editable"], true);
    let folders = member.ok("folders_list", json!({})).await;
    assert_eq!(folders, json!({ "folders": [] }));
}

#[tokio::test]
async fn updates_are_refused_with_advice() {
    let family = Family::new().await;
    let note = family.note("Plan", "one two one", Private).await;
    let id = &note.info.id;
    let client = Client::new(&family.app, &family.owner, "notes:write").await;
    family
        .write(&family.owner, id, "one two one!")
        .await
        .unwrap();

    let old = json!({ "id": id, "expected_version": 1, "content": "lost" });
    let conflict = client.refused("notes_update", old).await;
    assert!(conflict.contains("current version is 2"), "{conflict}");
    assert!(conflict.contains("Read the note again before updating"));

    for (change, advice) in [
        (json!({ "old_text": "three", "new_text": "" }), "exactly"),
        (
            json!({ "old_text": "one", "new_text": "" }),
            "more than once",
        ),
        (json!({ "old_text": "two" }), "together with new_text"),
        (
            json!({ "content": "x", "old_text": "two", "new_text": "" }),
            "Send either",
        ),
        (json!({}), "nothing to change"),
        // A model must not be able to publish an existing note, or believe that it has.
        (
            json!({ "title": "x", "visibility": "shared" }),
            "unknown field `visibility`",
        ),
    ] {
        let mut arguments = change;
        arguments["id"] = json!(id);
        arguments["expected_version"] = json!(2);
        let message = client.refused("notes_update", arguments).await;
        assert!(message.contains(advice), "{message}");
    }
    let unchanged = service::read(family.db(), &family.owner, id).await.unwrap();
    assert_eq!(unchanged.content_md, "one two one!");
    assert_eq!(unchanged.info.version, 2);

    let empty = client.refused("notes_append", json!({ "id": id, "text": "" }));
    assert_eq!(empty.await, "The text to add cannot be empty.");

    let unknown = client.request("tools/call", json!({ "name": "notes_purge" }));
    assert_eq!(unknown.await["error"]["code"], -32602);
}

#[tokio::test]
async fn internal_errors_are_only_logged() {
    let family = Family::new().await;
    let note = family.note("Plan", "text", Private).await;
    let directory = tempfile::tempdir().unwrap();
    let log = directory.path().join("log");
    let subscriber = tracing_subscriber::fmt()
        .with_writer(Mutex::new(
            File::options()
                .create(true)
                .append(true)
                .open(&log)
                .unwrap(),
        ))
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let client = Client::new(&family.app, &family.owner, "notes:write").await;
    family.app.execute("DROP TABLE note_tags").await;
    let message = client.refused("notes_list", json!({})).await;
    assert_eq!(message, "Something went wrong. Please try again.");

    let uri = format!("note://{}", note.info.id);
    for (method, params) in [
        ("resources/list", json!({})),
        ("resources/read", json!({ "uri": uri })),
    ] {
        fs::write(&log, "").unwrap();
        let response = client.request(method, params).await;
        let message = &response["error"]["message"];
        assert_eq!(message, "Something went wrong. Please try again.");
        let log = fs::read_to_string(&log).unwrap();
        assert!(log.contains("no such table: note_tags"), "{method}: {log}");
    }
}

#[tokio::test]
async fn summary_tells_who_changed_the_note_and_when() {
    let family = Family::new().await;
    let note = family.note("Plan", "text", Shared).await;
    let written = family.write(&family.member, &note.info.id, "changed").await;
    written.unwrap();
    family
        .app
        .execute("UPDATE notes SET updated_at = 1000000000")
        .await;
    let client = Client::new(&family.app, &family.owner, "").await;
    let listed = client.ok("notes_list", json!({})).await;
    let summary = &listed["notes"][0];
    assert_eq!(summary["owned_by_you"], true);
    assert_eq!(summary["last_changed_by"], "Ion");
    assert_eq!(summary["updated_at"], "2001-09-09T01:46:40Z");
}

#[tokio::test]
async fn long_notes_are_read_in_parts() {
    let family = Family::new().await;
    let content = "ăβ🎉x".repeat(15_000);
    let note = family.note("Long", &content, Private).await;
    let client = Client::new(&family.app, &family.owner, "notes:read").await;
    let read = async |arguments: Value| {
        let mut arguments = arguments;
        arguments["id"] = json!(note.info.id);
        client.read(arguments).await
    };

    let (first, start) = read(json!({})).await;
    assert_eq!(start.chars().count(), 50_000);
    assert_eq!(first["truncated"], true);
    assert_eq!(first["next_offset"], 50_000);
    let (last, end) = read(json!({ "offset": 50_000 })).await;
    assert_eq!(last["truncated"], false);
    assert!(last.get("next_offset").is_none());
    assert_eq!(start + &end, content);

    let (_, middle) = read(json!({ "offset": 1, "limit": 2 })).await;
    assert_eq!(middle, "β🎉");
    let (exact, _) = read(json!({ "offset": 59_999, "limit": 1 })).await;
    assert_eq!(exact["truncated"], false);
    let (beyond, nothing) = read(json!({ "offset": u64::MAX })).await;
    assert_eq!(
        (&beyond["truncated"], nothing.as_str()),
        (&json!(false), "")
    );
}

#[tokio::test]
async fn lists_are_filtered_and_continue_after_a_cursor() {
    let family = Family::new().await;
    for (title, visibility) in [("One", Private), ("Two", Shared), ("Three", Private)] {
        family.note(title, "text", visibility).await;
    }
    let client = Client::new(&family.app, &family.owner, "").await.modern();
    let first = client.ok("notes_list", json!({ "limit": 2 })).await;
    assert_eq!(first["notes"].as_array().unwrap().len(), 2);
    assert!(!first.to_string().contains("text"));
    let next = json!({ "limit": 2, "cursor": first["next_cursor"] });
    let second = client.ok("notes_list", next).await;
    assert_eq!(second["notes"].as_array().unwrap().len(), 1);
    assert!(second.get("next_cursor").is_none());

    let shared = client.ok("notes_list", json!({ "show": "shared" })).await;
    assert_eq!(titles(&shared), ["Two"]);
    let invalid = client.refused("notes_list", json!({ "cursor": "x" }));
    assert!(invalid.await.contains("cursor is not valid"));
    let invalid = client.refused("notes_list", json!({ "show": "everything" }));
    assert!(invalid.await.contains("everything"));
}

#[tokio::test]
async fn last_changed_notes_are_listed_as_resources() {
    let family = Family::new().await;
    for number in 0..21 {
        family.note(&number.to_string(), "text", Private).await;
    }
    let client = Client::new(&family.app, &family.owner, "").await.modern();
    let listed = client.request("resources/list", json!({})).await;
    let resources = listed["result"]["resources"].as_array().unwrap();
    let notes = resources.iter().filter(|resource| {
        let uri = resource["uri"].as_str().unwrap();
        uri.starts_with("note://")
    });
    assert_eq!(notes.count(), 20);
    assert_eq!(listed["result"]["cacheScope"], "private");

    let templates = client.request("resources/templates/list", json!({})).await;
    let template = &templates["result"]["resourceTemplates"][0];
    assert_eq!(template["uriTemplate"], "note://{id}");
    assert_eq!(template["mimeType"], "text/markdown");

    let missing = client.request("resources/read", json!({ "uri": "note://x" }));
    assert_eq!(missing.await["error"]["code"], -32602);
}

mod common;

use common::{
    family::{Family, through_mcp, whole},
    log::Log,
    mcp::{Client, MEMORY_TOOLS, TOKEN_NAME},
};
use mydrawers::notes::{
    model::{Actor, ActorKind, Visibility::Private, Visibility::Shared},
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
    assert_eq!(tools.len(), 14);
    for tool in tools {
        let hints = &tool["annotations"];
        let name = tool["name"].as_str().unwrap();
        assert_eq!(
            hints["readOnlyHint"],
            [&READ_TOOLS[..], &["memory_list", "memory_start"]]
                .concat()
                .contains(&name),
            "{name}"
        );
        let destructive = [
            "notes_update",
            "notes_trash",
            "memory_update",
            "memory_delete",
        ]
        .contains(&name);
        assert_eq!(hints["destructiveHint"], destructive, "{name}");
        if name.starts_with("folders_") {
            let description = tool["description"].as_str().unwrap();
            assert!(!description.contains("drawer"), "{name}");
        }
    }
}

#[tokio::test]
async fn read_only_token_neither_sees_nor_calls_the_writing_tools() {
    let family = Family::new().await;
    let note = family.note("Plan", "text", Private).await;
    let id = &note.info.id;
    let client = Client::new(&family.app, &family.owner, "notes:read").await;
    let modern = Client::new(&family.app, &family.owner, "notes:read").await;
    let visible = [&READ_TOOLS[..], &MEMORY_TOOLS].concat();
    assert_eq!(client.tool_names().await, visible);
    assert_eq!(modern.modern().tool_names().await, visible);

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
async fn each_token_reaches_only_its_modules() {
    let family = Family::new().await;
    let note = family.note("Plan", "text", Private).await;
    let id = &note.info.id;
    let uri = format!("note://{id}");
    for (scopes, tools, reads, writes) in [
        ("", 0, false, false),
        ("tasks:write", 22, false, false),
        ("notes:read", 9, true, false),
        ("notes:read tasks:write", 26, true, false),
        ("notes:write", 14, true, true),
    ] {
        let legacy = Client::new(&family.app, &family.owner, scopes).await;
        let modern = Client::new(&family.app, &family.owner, scopes).await;
        for client in [legacy, modern.modern()] {
            assert_eq!(client.tool_names().await.len(), tools, "{scopes}");
            for (tool, arguments, allowed) in [
                ("notes_read", json!({ "id": id }), reads),
                ("notes_append", json!({ "id": id, "text": "x" }), writes),
            ] {
                let called = client.call(tool, arguments).await;
                assert_eq!(called["isError"], !allowed, "{scopes}: {called}");
            }

            let listed = client.request("resources/list", json!({})).await;
            let listed = listed["result"]["resources"].as_array().unwrap();
            // The note, and the page that shows notes.
            assert_eq!(listed.len(), if reads { 2 } else { 0 }, "{scopes}");
            let templates = client.request("resources/templates/list", json!({}));
            let templates = templates.await["result"]["resourceTemplates"].clone();
            assert_eq!(templates.as_array().unwrap().len(), usize::from(reads));
            for uri in [uri.as_str(), "ui://mydrawers/note-view/v1"] {
                let read = client.request("resources/read", json!({ "uri": uri }));
                let read = read.await;
                assert_eq!(read["result"].is_object(), reads, "{scopes}: {read}");
                assert_eq!(read["error"].is_object(), !reads, "{scopes}: {read}");
            }
        }
    }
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
async fn a_shared_note_tells_who_changed_it_last() {
    let family = Family::new().await;
    let id = family.note("Plan", "text", Shared).await.info.id;
    let ana = Client::new(&family.app, &family.owner, "notes:read").await;
    let ion = Client::new(&family.app, &family.member, "notes:write").await;
    let check = async |client: &Client<'_>, owned: bool, changed: bool| {
        let listed = client.ok("notes_list", json!({})).await;
        let (read, _) = client.read(json!({ "id": id })).await;
        for note in [&listed["notes"][0], &read] {
            assert_eq!(note["owned_by_you"], owned, "{note}");
            assert_eq!(note["changed_by_you"], changed, "{note}");
        }
    };
    check(&ana, true, true).await;
    check(&ion, false, false).await;

    let appended = json!({ "id": id, "text": "More" });
    let appended = ion.ok("notes_append", appended).await;
    assert_eq!(appended["changed_by_you"], true);
    check(&ana, true, false).await;

    let other_app = Actor {
        label: "Other app".to_owned(),
        ..through_mcp(&family.owner)
    };
    let changed = service::update(family.db(), &other_app, &id, 2, whole("New")).await;
    changed.unwrap();
    check(&ana, true, true).await;
    check(&ion, false, false).await;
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
    let log = Log::start();
    let client = Client::new(&family.app, &family.owner, "notes:write").await;
    family.app.execute("DROP TABLE note_tags").await;
    let message = client.refused("notes_list", json!({})).await;
    assert_eq!(message, "Something went wrong. Please try again.");

    let uri = format!("note://{}", note.info.id);
    for (method, params) in [
        ("resources/list", json!({})),
        ("resources/read", json!({ "uri": uri })),
    ] {
        log.clear();
        let response = client.request(method, params).await;
        let message = &response["error"]["message"];
        assert_eq!(message, "Something went wrong. Please try again.");
        let log = log.text();
        assert!(log.contains("no such table: note_tags"), "{method}: {log}");
    }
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
async fn last_changed_notes_are_listed_as_resources() {
    let family = Family::new().await;
    for number in 0..21 {
        family.note(&number.to_string(), "text", Private).await;
    }
    let client = Client::new(&family.app, &family.owner, "notes:read")
        .await
        .modern();
    let listed = client.request("resources/list", json!({})).await;
    let resources = listed["result"]["resources"].as_array().unwrap();
    let notes = resources.iter().filter(|resource| {
        let uri = resource["uri"].as_str().unwrap();
        uri.starts_with("note://")
    });
    assert_eq!(notes.count(), 20);
    assert_eq!(listed["result"]["cacheScope"], "private");
}

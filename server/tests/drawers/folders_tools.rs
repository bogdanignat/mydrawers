use mydrawers::drawers::model::Visibility::Private;
use serde_json::{Value, json};

use crate::{
    common::{family::Family, mcp::Client},
    new_drawer, spec, state,
};

const NO_FOLDER: &str = "This folder does not exist.";

/// A private drawer of the owner, with a field to add up.
async fn receipts(family: &Family) -> String {
    let view_spec = json!({
        "layout": "table",
        "fields": [{ "key": "amount", "label": "Amount", "kind": "number", "unit": "RON" }],
    });
    let drawer = new_drawer(family, &family.owner, Private, spec(view_spec)).await;
    drawer.id
}

async fn folder(client: &Client<'_>, drawer: &str, name: &str, parent: Option<&Value>) -> Value {
    let new = json!({ "drawer_id": drawer, "name": name, "parent_id": parent });
    client.ok("drawer_folders_create", new).await["id"].clone()
}

/// One item for each title, amount and folder. Returns their ids.
async fn items(client: &Client<'_>, drawer: &str, new: &[(&str, &str, &Value)]) -> Vec<Value> {
    let new = new.iter().map(|(title, amount, folder)| {
        json!({ "title": title, "fields": { "amount": amount }, "folder_id": folder })
    });
    let new = json!({ "drawer_id": drawer, "items": new.collect::<Vec<_>>() });
    let created = client.ok("drawer_items_create", new).await;
    let created = created["items"].as_array().unwrap().iter();
    created.map(|item| item["id"].clone()).collect()
}

async fn refused(client: &Client<'_>, tool: &str, arguments: Value, reason: &str) {
    let message = client.refused(tool, arguments).await;
    assert!(message.contains(reason), "{tool}: {message}");
}

/// A call of each tool that changes folders. All succeed one after the other if the folder is empty.
fn changes(drawer: &str, folder: &Value, item: &Value) -> [(&'static str, Value); 4] {
    [
        (
            "drawer_folders_create",
            json!({ "drawer_id": drawer, "name": "New" }),
        ),
        (
            "drawer_folders_update",
            json!({ "drawer_id": drawer, "folder_id": folder, "name": "Renamed" }),
        ),
        (
            "drawer_items_move",
            json!({ "drawer_id": drawer, "item_ids": [item], "to_root": true }),
        ),
        (
            "drawer_folders_delete",
            json!({ "drawer_id": drawer, "folder_id": folder }),
        ),
    ]
}

#[tokio::test]
async fn a_token_that_only_reads_lists_the_folders_but_changes_nothing() {
    let family = Family::new().await;
    let drawer = receipts(&family).await;
    let writer = Client::new(&family.app, &family.owner, "drawers:write").await;
    let reader = Client::new(&family.app, &family.owner, "drawers:read").await;
    let empty = folder(&writer, &drawer, "Receipts", None).await;
    let lamp = items(&writer, &drawer, &[("Lamp", "1", &Value::Null)]).await;

    let before = state(&family).await;
    let names = reader.tool_names().await;
    assert!(names.iter().any(|name| name == "drawer_folders_list"));
    for (tool, arguments) in changes(&drawer, &empty, &lamp[0]) {
        assert!(!names.iter().any(|name| name == tool), "{tool}");
        refused(&reader, tool, arguments, "can only read drawers").await;
    }
    assert_eq!(state(&family).await, before);

    for (tool, arguments) in changes(&drawer, &empty, &lamp[0]) {
        writer.ok(tool, arguments).await;
    }
    let in_drawer = json!({ "drawer_id": drawer });
    for client in [&reader, &writer] {
        let listed = client.ok("drawer_folders_list", in_drawer.clone()).await;
        let folders = listed["folders"].as_array().unwrap();
        assert_eq!((folders.len(), &folders[0]["name"]), (1, &json!("New")));
    }
}

#[tokio::test]
async fn items_are_added_and_found_in_folders() {
    let family = Family::new().await;
    let drawer = receipts(&family).await;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let new = json!({ "drawer_id": drawer, "name": "Receipts" });
    let top = client.ok("drawer_folders_create", new).await;
    assert_eq!(top, json!({ "id": top["id"], "name": "Receipts" }));
    let top = &top["id"];
    let new = json!({ "drawer_id": drawer, "name": "2026", "parent_id": top });
    let year = client.ok("drawer_folders_create", new).await;
    let expected = json!({ "id": year["id"], "name": "2026", "parent_id": top });
    assert_eq!(year, expected);
    let year = &year["id"];

    let new = json!({ "drawer_id": drawer, "items": [
        { "title": "Lamp", "fields": { "amount": "0.1" }, "folder_id": top },
        { "title": "Chair", "fields": { "amount": "0.2" }, "folder_id": year },
        { "title": "Desk", "fields": { "amount": "100" } },
    ] });
    let created = client.ok("drawer_items_create", new).await;
    let created = &created["items"];
    assert_eq!(created[0]["folder_id"], *top);
    assert_eq!(created[1]["folder_id"], *year);
    assert!(created[2].get("folder_id").is_none());
    let trashed = items(&client, &drawer, &[("Old", "5", year)]).await;
    let trash = json!({ "drawer_id": drawer, "item_ids": trashed });
    client.ok("drawer_items_trash", trash).await;

    let in_drawer = json!({ "drawer_id": drawer });
    let listed = client.ok("drawer_folders_list", in_drawer).await;
    let expected = json!({ "folders": [
        { "id": year, "name": "2026", "parent_id": top, "path": "Receipts / 2026",
          "item_count": 1, "subfolder_count": 0 },
        { "id": top, "name": "Receipts", "path": "Receipts", "item_count": 1, "subfolder_count": 1 },
    ] });
    assert_eq!(listed, expected);

    for (index, folder) in [(0, Some(top)), (1, Some(year)), (2, None)] {
        let item = json!({ "drawer_id": drawer, "item_id": created[index]["id"] });
        let read = client.ok("drawer_items_read", item).await;
        assert_eq!(read.get("folder_id"), folder);
    }

    let no_folder = Value::Null;
    for (place, value, sum, expected) in [
        (
            "folder_id",
            top,
            "0.3",
            &[("Chair", year), ("Lamp", top)][..],
        ),
        ("folder_id", year, "0.2", &[("Chair", year)]),
        ("in_root", &json!(true), "100", &[("Desk", &no_folder)]),
        (
            "in_root",
            &json!(false),
            "100.3",
            &[("Chair", year), ("Desk", &no_folder), ("Lamp", top)],
        ),
    ] {
        let query = json!({ "drawer_id": drawer, place: value, "sum_field": "amount" });
        let found = client.ok("drawer_items_list", query).await;
        assert_eq!(found["total_matches"], expected.len());
        let group = &found["totals"]["groups"][0];
        assert_eq!(
            (&group["sum"], &group["unit"]),
            (&json!(sum), &json!("RON"))
        );
        assert_eq!(group["count"], expected.len());
        let found = found["items"].as_array().unwrap().iter();
        let mut found: Vec<_> = found
            .map(|item| (item["title"].as_str().unwrap(), &item["folder_id"]))
            .collect();
        found.sort_by_key(|(title, _)| *title);
        assert_eq!(found, expected);
    }
}

#[tokio::test]
async fn items_move_all_or_none() {
    let family = Family::new().await;
    let drawer = receipts(&family).await;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let top = folder(&client, &drawer, "Receipts", None).await;
    let year = folder(&client, &drawer, "2026", Some(&top)).await;
    let new = [("Lamp", "1", &top), ("Chair", "2", &Value::Null)];
    let ids = items(&client, &drawer, &new).await;
    let moved = |index: usize, title: &str, version: i64| {
        let id = ids[index].as_str().unwrap();
        let url = format!("http://localhost:8080/drawers/{drawer}/items/{id}");
        json!({ "id": id, "title": title, "version": version, "web_url": url })
    };

    let to_year = json!({ "drawer_id": drawer, "item_ids": ids, "folder_id": year });
    let mut expected = [moved(0, "Lamp", 2), moved(1, "Chair", 2)];
    for item in &mut expected {
        item["folder_id"] = year.clone();
    }
    // The second time they are already there.
    for _ in 0..2 {
        let result = client.ok("drawer_items_move", to_year.clone()).await;
        assert_eq!(result, json!({ "items": expected }));
    }

    let before = state(&family).await;
    let with_missing =
        json!({ "drawer_id": drawer, "item_ids": [ids[0], "missing"], "to_root": true });
    for reason in [
        "item_ids[1]: This item does not exist.",
        "Nothing in this call was saved",
    ] {
        refused(&client, "drawer_items_move", with_missing.clone(), reason).await;
    }
    let none = json!({ "drawer_id": drawer, "item_ids": [], "to_root": true });
    refused(&client, "drawer_items_move", none, "between 1 and 100").await;
    let nowhere = "Send either folder_id or to_root: true.";
    for (place, reason) in [
        (json!({}), nowhere),
        (json!({ "folder_id": null, "to_root": false }), nowhere),
        (
            json!({ "folder_id": top, "to_root": true }),
            "Send either folder_id or to_root, not both.",
        ),
    ] {
        let mut sent = place;
        sent["drawer_id"] = json!(drawer);
        sent["item_ids"] = json!(ids);
        refused(&client, "drawer_items_move", sent, reason).await;
    }
    assert_eq!(state(&family).await, before);

    let to_root = json!({ "drawer_id": drawer, "item_ids": [ids[0]], "to_root": true });
    let result = client.ok("drawer_items_move", to_root).await;
    assert_eq!(result, json!({ "items": [moved(0, "Lamp", 3)] }));
    let to_root =
        json!({ "drawer_id": drawer, "item_ids": [ids[1]], "folder_id": null, "to_root": true });
    let result = client.ok("drawer_items_move", to_root).await;
    assert_eq!(result, json!({ "items": [moved(1, "Chair", 3)] }));
}

#[tokio::test]
async fn folders_are_renamed_moved_and_deleted() {
    let family = Family::new().await;
    let drawer = receipts(&family).await;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let top = folder(&client, &drawer, "Receipts", None).await;
    let year = folder(&client, &drawer, "2026", Some(&top)).await;
    let lamp = items(&client, &drawer, &[("Lamp", "1", &year)]).await;
    let change = |mut change: Value| {
        change["drawer_id"] = json!(drawer);
        change["folder_id"] = year.clone();
        change
    };

    for (sent, expected) in [
        (
            json!({ "name": "2027" }),
            json!({ "id": year, "name": "2027", "parent_id": top }),
        ),
        (
            json!({ "move_to_root": true }),
            json!({ "id": year, "name": "2027" }),
        ),
        (
            json!({ "name": "2026", "parent_id": top, "move_to_root": false }),
            json!({ "id": year, "name": "2026", "parent_id": top }),
        ),
    ] {
        let updated = client.ok("drawer_folders_update", change(sent)).await;
        assert_eq!(updated, expected);
    }

    let before = state(&family).await;
    for (sent, reason) in [
        (
            json!({ "parent_id": top, "move_to_root": true }),
            "Send either parent_id or move_to_root, not both.",
        ),
        (json!({ "move_to_root": false }), "Send a new name"),
        (json!({ "parent_id": year }), "cannot be moved into itself"),
    ] {
        refused(&client, "drawer_folders_update", change(sent), reason).await;
    }
    // One has a subfolder, the other an item.
    for id in [&top, &year] {
        let delete = json!({ "drawer_id": drawer, "folder_id": id });
        let reason = "Only an empty folder can be deleted.";
        refused(&client, "drawer_folders_delete", delete, reason).await;
    }
    assert_eq!(state(&family).await, before);

    let to_root = json!({ "drawer_id": drawer, "item_ids": lamp, "to_root": true });
    client.ok("drawer_items_move", to_root).await;
    for id in [&year, &top] {
        let delete = json!({ "drawer_id": drawer, "folder_id": id });
        let deleted = client.ok("drawer_folders_delete", delete).await;
        assert_eq!(deleted["id"], *id);
        assert!(deleted["message"].as_str().unwrap().contains("deleted"));
    }
    let listed = client.ok("drawer_folders_list", json!({ "drawer_id": drawer }));
    assert_eq!(listed.await, json!({ "folders": [] }));
}

#[tokio::test]
async fn folders_are_used_only_in_their_own_drawer() {
    let family = Family::new().await;
    let (drawer, other) = (receipts(&family).await, receipts(&family).await);
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let own = folder(&client, &drawer, "Receipts", None).await;
    let foreign = folder(&client, &other, "Foreign", None).await;
    let lamp = items(&client, &drawer, &[("Lamp", "1", &own)]).await;

    let before = state(&family).await;
    let both = "Send either folder_id or in_root, not both.";
    let needs_drawer = "Filtering by folder needs a `drawer_id`";
    for (arguments, reason) in [
        (
            json!({ "drawer_id": drawer, "folder_id": own, "in_root": true }),
            both,
        ),
        (json!({ "folder_id": own }), needs_drawer),
        (json!({ "in_root": true }), needs_drawer),
        (
            json!({ "drawer_id": drawer, "folder_id": foreign }),
            NO_FOLDER,
        ),
    ] {
        refused(&client, "drawer_items_list", arguments, reason).await;
    }
    let new = json!([{ "title": "Chair" }, { "title": "Desk", "folder_id": foreign }]);
    for (tool, arguments) in [
        (
            "drawer_items_create",
            json!({ "drawer_id": drawer, "items": new }),
        ),
        (
            "drawer_items_move",
            json!({ "drawer_id": drawer, "item_ids": lamp, "folder_id": foreign }),
        ),
        (
            "drawer_folders_create",
            json!({ "drawer_id": drawer, "name": "New", "parent_id": foreign }),
        ),
        (
            "drawer_folders_update",
            json!({ "drawer_id": drawer, "folder_id": own, "parent_id": foreign }),
        ),
        (
            "drawer_folders_update",
            json!({ "drawer_id": drawer, "folder_id": foreign, "name": "New" }),
        ),
        (
            "drawer_folders_delete",
            json!({ "drawer_id": drawer, "folder_id": foreign }),
        ),
    ] {
        refused(&client, tool, arguments, NO_FOLDER).await;
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn folders_of_private_drawers_of_others_do_not_exist() {
    let family = Family::new().await;
    let drawer = receipts(&family).await;
    let ana = Client::new(&family.app, &family.owner, "drawers:write").await;
    let secret = folder(&ana, &drawer, "Secret", None).await;
    let lamp = items(&ana, &drawer, &[("Lamp", "1", &Value::Null)]).await;

    let before = state(&family).await;
    let reads = [
        ("drawer_folders_list", json!({ "drawer_id": drawer })),
        (
            "drawer_items_list",
            json!({ "drawer_id": drawer, "folder_id": secret }),
        ),
    ];
    for actor in [&family.member, &family.admin] {
        let client = Client::new(&family.app, actor, "drawers:write").await;
        let changes = changes(&drawer, &secret, &lamp[0]);
        for (tool, arguments) in reads.iter().chain(&changes) {
            let reason = "This drawer does not exist.";
            refused(&client, tool, arguments.clone(), reason).await;
        }
    }
    assert_eq!(state(&family).await, before);
}

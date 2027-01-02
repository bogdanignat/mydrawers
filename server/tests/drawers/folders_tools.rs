use mydrawers::drawers::model::Visibility::Private;
use serde_json::{Value, json};

use crate::{
    common::{family::Family, mcp::Client},
    new_drawer, spec, state,
};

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

/// An item in this folder. Returns its id.
async fn item(client: &Client<'_>, drawer: &str, amount: &str, folder: &Value) -> Value {
    let new = json!({ "title": "Lamp", "fields": { "amount": amount }, "folder_id": folder });
    let new = json!({ "drawer_id": drawer, "items": [new] });
    let created = client.ok("drawer_items_create", new).await;
    assert_eq!(created["items"][0]["folder_id"], *folder);
    created["items"][0]["id"].clone()
}

async fn refused(client: &Client<'_>, tool: &str, arguments: Value, reason: &str) {
    let message = client.refused(tool, arguments).await;
    assert!(message.contains(reason), "{tool}: {message}");
}

/// A call of each tool that changes folders. All succeed one after the other if the folder has only this item.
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
async fn only_who_may_write_changes_the_folders() {
    let family = Family::new().await;
    let drawer = receipts(&family).await;
    let writer = Client::new(&family.app, &family.owner, "drawers:write").await;
    let reader = Client::new(&family.app, &family.owner, "drawers:read").await;
    let top = folder(&writer, &drawer, "Receipts", None).await;
    let lamp = item(&writer, &drawer, "1", &top).await;
    let changes = changes(&drawer, &top, &lamp);
    let in_drawer = json!({ "drawer_id": drawer });
    let in_folder = json!({ "drawer_id": drawer, "folder_id": top });

    let before = state(&family).await;
    for (tool, arguments) in changes.clone() {
        refused(&reader, tool, arguments, "can only read drawers").await;
    }
    for actor in [&family.member, &family.admin] {
        let stranger = Client::new(&family.app, actor, "drawers:write").await;
        let reads = [
            ("drawer_folders_list", in_drawer.clone()),
            ("drawer_items_list", in_folder.clone()),
        ];
        for (tool, arguments) in reads.into_iter().chain(changes.clone()) {
            refused(&stranger, tool, arguments, "This drawer does not exist.").await;
        }
    }
    assert_eq!(state(&family).await, before);

    for (tool, arguments) in changes {
        writer.ok(tool, arguments).await;
    }
    let listed = reader.ok("drawer_folders_list", in_drawer).await;
    let folders = listed["folders"].as_array().unwrap();
    assert_eq!((folders.len(), &folders[0]["name"]), (1, &json!("New")));
}

#[tokio::test]
async fn folders_and_their_items_are_listed_and_moved() {
    let family = Family::new().await;
    let drawer = receipts(&family).await;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let top = folder(&client, &drawer, "Receipts", None).await;
    let year = folder(&client, &drawer, "2026", Some(&top)).await;
    item(&client, &drawer, "0.1", &top).await;
    item(&client, &drawer, "0.2", &year).await;
    let loose = item(&client, &drawer, "100", &Value::Null).await;

    let listed = client.ok("drawer_folders_list", json!({ "drawer_id": drawer }));
    let expected = json!({ "folders": [
        { "id": year, "name": "2026", "parent_id": top, "path": "Receipts / 2026",
          "item_count": 1, "subfolder_count": 0 },
        { "id": top, "name": "Receipts", "path": "Receipts", "item_count": 1, "subfolder_count": 1 },
    ] });
    assert_eq!(listed.await, expected);
    for (place, value, count, sum) in [
        ("folder_id", &top, 2, "0.3"),
        ("in_root", &json!(true), 1, "100"),
        ("in_root", &json!(false), 3, "100.3"),
    ] {
        let query = json!({ "drawer_id": drawer, place: value, "sum_field": "amount" });
        let found = client.ok("drawer_items_list", query).await;
        assert_eq!(found["total_matches"], count, "{place}: {value}");
        assert_eq!(found["totals"]["groups"][0]["sum"], sum);
    }

    let to_year = json!({ "drawer_id": drawer, "item_ids": [loose], "folder_id": year });
    let moved = client.ok("drawer_items_move", to_year).await;
    let moved = &moved["items"][0];
    assert_eq!((&moved["folder_id"], &moved["version"]), (&year, &json!(2)));
    let read = json!({ "drawer_id": drawer, "item_id": loose });
    let read = client.ok("drawer_items_read", read).await;
    assert_eq!(read["folder_id"], year);

    for (mut change, expected) in [
        (
            json!({ "move_to_root": true }),
            json!({ "id": year, "name": "2026" }),
        ),
        (
            json!({ "name": "2027", "parent_id": top, "move_to_root": false }),
            json!({ "id": year, "name": "2027", "parent_id": top }),
        ),
    ] {
        change["drawer_id"] = json!(drawer);
        change["folder_id"] = year.clone();
        let updated = client.ok("drawer_folders_update", change).await;
        assert_eq!(updated, expected);
    }
}

#[tokio::test]
async fn unclear_places_are_refused() {
    let family = Family::new().await;
    let (drawer, other) = (receipts(&family).await, receipts(&family).await);
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let own = folder(&client, &drawer, "Receipts", None).await;
    let year = folder(&client, &drawer, "2026", Some(&own)).await;
    let foreign = folder(&client, &other, "Foreign", None).await;
    let lamp = item(&client, &drawer, "1", &own).await;

    let before = state(&family).await;
    let needs_drawer = "Filtering by folder needs a `drawer_id`";
    let nowhere = "Send either folder_id or to_root: true.";
    for (tool, arguments, reason) in [
        (
            "drawer_items_list",
            json!({ "drawer_id": drawer, "folder_id": own, "in_root": true }),
            "Send either folder_id or in_root, not both.",
        ),
        (
            "drawer_items_list",
            json!({ "folder_id": own }),
            needs_drawer,
        ),
        (
            "drawer_items_list",
            json!({ "in_root": true }),
            needs_drawer,
        ),
        (
            "drawer_items_move",
            json!({ "drawer_id": drawer, "item_ids": [lamp] }),
            nowhere,
        ),
        (
            "drawer_items_move",
            json!({ "drawer_id": drawer, "item_ids": [lamp], "folder_id": null, "to_root": false }),
            nowhere,
        ),
        (
            "drawer_items_move",
            json!({ "drawer_id": drawer, "item_ids": [lamp], "folder_id": year, "to_root": true }),
            "Send either folder_id or to_root, not both.",
        ),
        (
            "drawer_items_move",
            json!({ "drawer_id": drawer, "item_ids": [lamp], "folder_id": foreign }),
            "This folder does not exist.",
        ),
        (
            "drawer_folders_update",
            json!({ "drawer_id": drawer, "folder_id": year, "parent_id": own, "move_to_root": true }),
            "Send either parent_id or move_to_root, not both.",
        ),
        (
            "drawer_folders_update",
            json!({ "drawer_id": drawer, "folder_id": year, "move_to_root": false }),
            "Send a new name or a new parent for the folder.",
        ),
        // Not even the name is changed.
        (
            "drawer_folders_update",
            json!({ "drawer_id": drawer, "folder_id": year, "name": "2027", "parent_id": year }),
            "A folder cannot be moved into itself.",
        ),
    ] {
        refused(&client, tool, arguments, reason).await;
    }
    assert_eq!(state(&family).await, before);
}

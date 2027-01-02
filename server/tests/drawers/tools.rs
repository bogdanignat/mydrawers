use mydrawers::{
    drawers::{
        files::{self, NewFile},
        items,
        model::{
            Actor, DrawerUpdate,
            Visibility::{Private, Shared},
        },
        service,
    },
    storage::Storage,
};
use serde_json::{Value, json};

use crate::{
    add, books,
    common::{
        TestApp,
        drawers::{PNG, stored},
        family::{Family, through_mcp},
        mcp::{Client, MEMORY_TOOLS, token},
    },
    drawer, fields,
    files::Shelf,
    new_drawer, spec, state, titled,
};

const READ_TOOLS: [&str; 13] = [
    "drawer_charts_read",
    "drawer_comments_list",
    "drawer_files_text_read",
    "drawer_folders_list",
    "drawer_items_history",
    "drawer_items_list",
    "drawer_items_read",
    "drawer_people_list",
    "drawer_series_list",
    "drawer_values_query",
    "drawers_list",
    "drawers_read",
    "drawers_trash_list",
];
const WRITE_TOOLS: [&str; 23] = [
    "drawer_comments_add",
    "drawer_comments_delete",
    "drawer_files_add",
    "drawer_files_text_write",
    "drawer_files_upload_link",
    "drawer_folders_create",
    "drawer_folders_delete",
    "drawer_folders_update",
    "drawer_items_batch_update",
    "drawer_items_create",
    "drawer_items_link",
    "drawer_items_move",
    "drawer_items_restore",
    "drawer_items_revert",
    "drawer_items_trash",
    "drawer_items_unlink",
    "drawer_items_update",
    "drawer_values_delete",
    "drawer_values_save",
    "drawers_create",
    "drawers_restore",
    "drawers_trash",
    "drawers_update",
];

/// Calls a tool that has to fail with this reason.
async fn refused(client: &Client<'_>, tool: &str, arguments: &Value, reason: &str) {
    let message = client.refused(tool, arguments.clone()).await;
    assert!(message.contains(reason), "{tool}: {message}");
}

#[tokio::test]
async fn each_token_reaches_only_the_tools_it_allows() {
    let family = Family::new().await;
    let before = state(&family).await;
    let mut all = [&READ_TOOLS[..], &WRITE_TOOLS].concat();
    all.sort();
    for (scopes, allowed, reason) in [
        ("drawers:read", &READ_TOOLS[..], "can only read drawers"),
        ("drawers:write", &all, ""),
        ("notes:write tasks:write", &[], "has no access to drawers"),
    ] {
        let client = Client::new(&family.app, &family.owner, scopes).await;
        let mut seen = client.tool_names().await;
        seen.retain(|name| name.starts_with("drawer"));
        assert_eq!(seen, allowed, "{scopes}");
        for tool in all.iter().filter(|tool| !allowed.contains(tool)) {
            refused(&client, tool, &json!({}), reason).await;
        }
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn the_inbox_needs_tasks_or_drawers() {
    let family = Family::new().await;
    let both = &["inbox_acknowledge", "inbox_read"][..];
    for (scopes, allowed) in [
        ("drawers:read", &["inbox_read"][..]),
        ("drawers:write", both),
        ("tasks:read", &["inbox_read"]),
        ("tasks:write", both),
        ("tasks:write drawers:write", both),
        ("notes:write", &[]),
    ] {
        let client = Client::new(&family.app, &family.owner, scopes).await;
        let mut seen = client.tool_names().await;
        seen.retain(|name| name.starts_with("inbox"));
        seen.sort();
        assert_eq!(seen, allowed, "{scopes}");
        for tool in both.iter().filter(|tool| !allowed.contains(tool)) {
            let reason = match allowed.is_empty() {
                true => "no access to tasks or drawers",
                false => "can only read the inbox",
            };
            refused(&client, tool, &json!({ "ids": ["x"] }), reason).await;
        }
    }
}

#[tokio::test]
async fn the_tools_are_missing_without_the_module() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "notes")]).await;
    let token = token(&app.state.db, &app.user_id, "notes:read drawers:write").await;
    let client = Client::with_token(&app, &token);
    let names = client.tool_names().await;
    assert_eq!(names.len(), 4 + MEMORY_TOOLS.len());
    let missing = |name: &String| name.starts_with("drawer") || name.starts_with("inbox");
    assert!(!names.iter().any(missing));
    let unknown = client.request("tools/call", json!({ "name": "drawers_list" }));
    assert_eq!(unknown.await["error"]["code"], -32602);
}

#[tokio::test]
async fn every_tool_says_what_it_does() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let response = client.request("tools/list", json!({})).await;
    for tool in response["result"]["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        if !name.starts_with("drawer") {
            continue;
        }
        let hints = &tool["annotations"];
        assert_eq!(hints["readOnlyHint"], READ_TOOLS.contains(&name), "{name}");
        // Saving values or the text of a file replaces the old ones.
        let destructive = ["_update", "_trash", "_delete", "_save", "_write", "_revert"];
        // Unlike the other updates, that of a folder replaces no content.
        let destructive =
            name != "drawer_folders_update" && destructive.iter().any(|end| name.ends_with(end));
        assert_eq!(hints["destructiveHint"], destructive, "{name}");
    }
}

#[tokio::test]
async fn a_view_spec_has_all_that_its_schema_requires() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "drawers:read").await;
    let response = client.request("tools/list", json!({})).await;
    let mut tools = response["result"]["tools"].as_array().unwrap().iter();
    let tool = tools.find(|tool| tool["name"] == "drawers_read").unwrap();
    let schema = &tool["outputSchema"]["properties"]["view_spec"];
    // A client refuses the whole answer if one of them is missing.
    let has_all = |value: &Value, schema: &Value| {
        for key in schema["required"].as_array().unwrap() {
            assert!(value.get(key.as_str().unwrap()).is_some(), "{key}");
        }
    };
    let mut with_charts = books();
    with_charts["fields"][1]["unit"] = json!("pages");
    let price =
        json!({ "key": "price", "label": "Price", "kind": "number", "unit_from": "author" });
    with_charts["fields"].as_array_mut().unwrap().push(price);
    with_charts["charts"] = json!([
        { "series": "km" },
        { "field": "pages", "by": "due_on", "from": "2025-01-01", "to": "2025-12-31" },
    ]);
    for (view_spec, count) in [(books(), 0), (with_charts, 2)] {
        let drawer = new_drawer(&family, &family.owner, Private, spec(view_spec)).await;
        let arguments = json!({ "drawer_id": drawer.id });
        let read = client.ok("drawers_read", arguments).await;
        has_all(&read["view_spec"], schema);
        let field_schema = &schema["properties"]["fields"]["items"];
        for field in read["view_spec"]["fields"].as_array().unwrap() {
            has_all(field, field_schema);
            for key in field.as_object().unwrap().keys() {
                assert!(field_schema["properties"].get(key).is_some(), "{key}");
            }
        }
        let charts = read["view_spec"]["charts"].as_array().unwrap();
        assert_eq!(charts.len(), count);
        let chart_schema = &schema["properties"]["charts"]["items"];
        let required = chart_schema["required"].as_array().unwrap();
        assert_eq!(required.len(), 5);
        for day in ["from", "to"] {
            assert!(chart_schema["properties"].get(day).is_some(), "{day}");
            assert!(!required.contains(&json!(day)), "{day}");
        }
        for chart in charts {
            has_all(chart, chart_schema);
            // Nor may it have a key that the schema does not know.
            for key in chart.as_object().unwrap().keys() {
                assert!(chart_schema["properties"].get(key).is_some(), "{key}");
            }
        }
    }
}

#[tokio::test]
async fn a_drawer_of_books_goes_through_the_tools() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let spec = json!({
        "layout": "shelf",
        "accent": "amber",
        "fields": [
            { "key": "author", "label": "Author", "kind": "text" },
            { "key": "status", "label": "Status", "kind": "choice", "choices": ["To read", "Read"] },
        ],
        "subtitle": "author",
        "badge": "status",
    });
    let new = json!({ "name": "Books", "view_spec": spec });
    let drawer = client.ok("drawers_create", new).await;
    let id = drawer["id"].as_str().unwrap();
    let url = format!("http://localhost:8080/drawers/{id}");
    assert_eq!(drawer["web_url"], url);
    assert_eq!(drawer["visibility"], "private");
    assert_eq!(drawer["owned_by_you"], true);
    assert_eq!(drawer["view_spec"]["layout"], "shelf");

    let books = (0..10).map(|number| {
        let author = if number < 3 { "Rebreanu" } else { "Austen" };
        let fields = json!({ "author": author, "status": "To read" });
        json!({ "title": format!("Book {number}"), "notes": "Gift", "fields": fields })
    });
    let new = json!({ "drawer_id": id, "items": books.collect::<Vec<_>>() });
    let created = client.ok("drawer_items_create", new).await;
    let created = created["items"].as_array().unwrap();
    assert_eq!(created.len(), 10);
    let book = &created[0];
    let book_url = format!("{url}/items/{}", book["id"].as_str().unwrap());
    let expected =
        json!({ "id": book["id"], "title": "Book 0", "version": 1, "web_url": book_url });
    assert_eq!(*book, expected);

    let query = json!({ "drawer_id": id, "query": "rebreanu", "limit": 2 });
    let found = client.ok("drawer_items_list", query).await;
    assert_eq!(found["items"].as_array().unwrap().len(), 2);
    assert_eq!(found["has_more"], true);
    assert_eq!(found["drawer_web_url"], url);

    let item = json!({ "drawer_id": id, "item_id": book["id"] });
    let mut change = item.clone();
    change["expected_version"] = json!(1);
    change["fields"] = json!({ "status": "Read" });
    change["due_on"] = json!("2027-03-01");
    let mut expected = json!({
        "id": book["id"], "drawer_id": id, "title": "Book 0", "notes": "Gift",
        "fields": { "author": "Rebreanu", "status": "Read" }, "due_on": "2027-03-01",
        "version": 2, "changed_by_you": true, "web_url": book_url, "files": [],
    });
    assert_eq!(client.ok("drawer_items_update", change).await, expected);
    // Only this one also has the comments and the links.
    let mut read = expected.clone();
    read["comment_count"] = json!(0);
    read["comments"] = json!([]);
    read["links"] = json!([]);
    assert_eq!(client.ok("drawer_items_read", item.clone()).await, read);
    let due = json!({ "drawer_id": id, "date_to": "2027-03-01" });
    let due = client.ok("drawer_items_list", due).await;
    assert_eq!(due["items"][0]["web_url"], book_url);
    assert_eq!(due["items"].as_array().unwrap().len(), 1);

    let mut clear = item.clone();
    clear["expected_version"] = json!(2);
    clear["fields"] = json!({ "author": "" });
    clear["due_on"] = json!("");
    expected["version"] = json!(3);
    expected["fields"] = json!({ "status": "Read" });
    expected.as_object_mut().unwrap().remove("due_on");
    assert_eq!(client.ok("drawer_items_update", clear).await, expected);

    let batch = json!({ "drawer_id": id, "item_ids": [book["id"]] });
    let trashed = client.ok("drawer_items_trash", batch).await;
    assert_eq!(trashed["moved"], 1);
    let message = trashed["message"].as_str().unwrap();
    assert!(message.contains("drawer_items_restore") && message.contains("web app"));
    let trash = client.ok("drawers_trash_list", json!({})).await;
    let in_trash = &trash["items"][0];
    let expected = json!({
        "id": book["id"], "title": "Book 0", "drawer_id": id, "drawer_name": "Books",
        "trashed_at": in_trash["trashed_at"],
    });
    assert_eq!(*in_trash, expected);
    // A field that is no longer in the drawer is not shown.
    let spec = json!({ "layout": "list" });
    let change = json!({ "drawer_id": id, "expected_version": 1, "view_spec": spec });
    let updated = client.ok("drawers_update", change).await;
    assert_eq!(updated, json!({ "id": id, "version": 2 }));
    let read = client.ok("drawers_read", json!({ "drawer_id": id })).await;
    assert_eq!(
        (&read["item_count"], &read["version"]),
        (&json!(9), &json!(2))
    );
    let listed = client.ok("drawers_list", json!({})).await;
    assert_eq!(listed, json!({ "drawers": [read] }));
    let items = client.ok("drawer_items_list", json!({ "drawer_id": id }));
    assert_eq!(items.await["items"][0]["fields"], json!({}));

    let drawer = json!({ "drawer_id": id });
    client.ok("drawers_trash", drawer.clone()).await;
    let listed = client.ok("drawers_list", json!({})).await;
    assert_eq!(listed, json!({ "drawers": [] }));
    let trash = client.ok("drawers_trash_list", json!({})).await;
    assert_eq!(trash["drawers"][0]["id"], id);
    let reason = "Restore the drawer first";
    refused(&client, "drawer_items_restore", &item, reason).await;
    let restored = client.ok("drawers_restore", drawer).await;
    assert!(restored["message"].as_str().unwrap().contains("private"));
    client.ok("drawer_items_restore", item.clone()).await;
    client.ok("drawer_items_read", item).await;
    let empty = json!({ "drawers": [], "items": [] });
    assert_eq!(client.ok("drawers_trash_list", json!({})).await, empty);
}

#[tokio::test]
async fn an_item_is_read_with_its_files_but_not_their_content() {
    let shelf = Shelf::new().await;
    let (family, item) = (&shelf.family, &shelf.item);
    let storage = Storage::in_memory();
    for (name, content) in [("Ion.epub", &b"book"[..]), ("Ion.png", PNG)] {
        let added = shelf.upload(&storage, NewFile::new(name, content.into()));
        assert_eq!(added.await, "ok");
    }
    let client = Client::new(&family.app, &family.member, "drawers:read").await;
    let arguments = json!({ "drawer_id": shelf.drawer, "item_id": item });
    let read = client.ok("drawer_items_read", arguments).await;
    let stored = files::list_for_item(family.db(), &family.member, item).await;
    let stored = stored.unwrap();
    let expected = |index: usize, name: &str, size: usize, is_image: bool| {
        let id = &stored[index].id;
        let url = format!("http://localhost:8080/files/{id}");
        json!({
            "id": id, "name": name, "size_bytes": size, "is_image": is_image, "download_url": url,
            "has_text": false,
        })
    };
    let expected = [
        expected(0, "Ion.epub", 4, false),
        expected(1, "Ion.png", PNG.len(), true),
    ];
    assert_eq!(read["files"], json!(expected));
}

#[tokio::test]
async fn the_tools_leave_the_files_in_the_storage() {
    let mut shelf = Shelf::new().await;
    let storage = Storage::in_memory();
    shelf.family.app.state.storage = Some(storage.clone());
    let book = |name| NewFile::new(name, "book".into());
    assert_eq!(shelf.upload(&storage, book("Ion")).await, "ok");
    let added = shelf.upload_batch(&storage, vec![book("Emma")]).await;
    assert_eq!((added, stored(&storage)), ("ok", 2));

    let client = Client::new(&shelf.family.app, &shelf.family.owner, "drawers:write").await;
    let batch = json!({ "drawer_id": shelf.drawer, "item_ids": [shelf.item] });
    client.ok("drawer_items_trash", batch).await;
    let drawer = json!({ "drawer_id": shelf.drawer });
    client.ok("drawers_trash", drawer).await;
    assert_eq!((shelf.known().await, stored(&storage)), ([2, 2, 2], 2));
}

/// A call of each tool that works on this drawer and this item.
fn calls(drawer_id: &str, item_id: &str) -> [(&'static str, Value); 8] {
    let drawer = json!({ "drawer_id": drawer_id });
    let item = json!({ "drawer_id": drawer_id, "item_id": item_id });
    let with = |base: &Value, key: &str, value: Value| {
        let mut call = base.clone();
        call[key] = value;
        call
    };
    let rename = json!({ "drawer_id": drawer_id, "expected_version": 1, "name": "x" });
    let retitle = with(
        &with(&item, "expected_version", json!(1)),
        "title",
        json!("x"),
    );
    [
        ("drawers_read", drawer.clone()),
        ("drawer_items_list", drawer.clone()),
        (
            "drawer_items_create",
            with(&drawer, "items", json!([{ "title": "x" }])),
        ),
        ("drawers_update", rename),
        ("drawers_trash", drawer),
        ("drawer_items_read", item.clone()),
        ("drawer_items_update", retitle),
        (
            "drawer_items_trash",
            json!({ "drawer_id": drawer_id, "item_ids": [item_id] }),
        ),
    ]
}

#[tokio::test]
async fn private_drawers_of_others_do_not_exist() {
    let family = Family::new().await;
    let private = drawer(&family, &family.owner, Private).await.id;
    let secret = add(&family, &family.owner, &private, titled("Secret"))
        .await
        .id;
    let shared = drawer(&family, &family.owner, Shared).await.id;
    let before = state(&family).await;
    for actor in [&family.member, &family.admin] {
        let client = Client::new(&family.app, actor, "drawers:write").await;
        let listed = client.ok("drawers_list", json!({})).await;
        let listed = listed["drawers"].as_array().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["id"], shared);
        assert_eq!(listed[0]["owned_by_you"], false);
        assert_eq!(listed[0]["owner_name"], "Ana");
        for (tool, arguments) in calls(&private, &secret) {
            refused(&client, tool, &arguments, "This drawer does not exist").await;
        }
    }
    // The owner sees both drawers, but the item is only in the first one.
    for actor in [&family.member, &family.admin, &family.owner] {
        let client = Client::new(&family.app, actor, "drawers:write").await;
        for (tool, arguments) in &calls(&shared, &secret)[5..] {
            refused(&client, tool, arguments, "This item does not exist").await;
        }
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn members_change_only_the_items_of_a_shared_drawer() {
    let family = Family::new().await;
    let id = drawer(&family, &family.owner, Shared).await.id;
    let item = add(&family, &family.owner, &id, titled("Ion")).await.id;
    let ion = Client::new(&family.app, &family.member, "drawers:write").await;
    let before = state(&family).await;
    for (tool, arguments) in &calls(&id, &item)[3..5] {
        refused(&ion, tool, arguments, "Only the owner").await;
    }
    assert_eq!(state(&family).await, before);
    for (tool, arguments) in &calls(&id, &item)[5..] {
        ion.ok(tool, arguments.clone()).await;
    }

    let maria = Client::new(&family.app, &family.admin, "drawers:write").await;
    let unshare = json!({ "drawer_id": id, "expected_version": 1, "visibility": "private" });
    let updated = maria.ok("drawers_update", unshare).await;
    assert_eq!(updated, json!({ "id": id, "version": 2 }));
    let gone = json!({ "drawer_id": id });
    refused(&maria, "drawers_read", &gone, "drawers_list").await;
}

#[tokio::test]
async fn an_item_of_a_shared_drawer_tells_who_changed_it_last() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Shared).await.id;
    let item = add(&family, owner, &id, titled("Ion")).await.id;
    let ana = Client::new(&family.app, owner, "drawers:read").await;
    let ion = Client::new(&family.app, &family.member, "drawers:write").await;
    let in_drawer = json!({ "drawer_id": id });
    let place = json!({ "drawer_id": id, "item_id": item });
    let check = async |client: &Client<'_>, changed: bool| {
        let listed = client.ok("drawer_items_list", in_drawer.clone()).await;
        let found = client.ok("drawer_items_list", json!({})).await;
        let read = client.ok("drawer_items_read", place.clone()).await;
        for item in [&listed["items"][0], &found["items"][0], &read] {
            assert_eq!(item["changed_by_you"], changed, "{item}");
        }
    };
    check(&ana, true).await;
    check(&ion, false).await;

    let mut change = place.clone();
    change["expected_version"] = json!(1);
    change["notes"] = json!("New");
    let updated = ion.ok("drawer_items_update", change).await;
    assert_eq!(updated["changed_by_you"], true);
    check(&ana, false).await;

    let other_app = Actor {
        label: "Other app".to_owned(),
        ..through_mcp(owner)
    };
    let changed = items::update(db, &other_app, &item, 2, titled("Emma")).await;
    changed.unwrap();
    check(&ana, true).await;
    check(&ion, false).await;
}

#[tokio::test]
async fn bad_changes_are_refused_with_advice() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Private).await.id;
    let item = add(&family, owner, &id, titled("Ion")).await.id;
    let renamed = DrawerUpdate {
        name: Some("Novels".to_owned()),
        ..Default::default()
    };
    service::update(db, owner, &id, 1, renamed).await.unwrap();
    let read = fields(&[("status", "Read")]);
    items::update(db, owner, &item, 1, read).await.unwrap();
    let client = Client::new(&family.app, owner, "drawers:write").await;

    let before = state(&family).await;
    let calls = calls(&id, &item);
    for index in [3, 6] {
        let (tool, arguments) = &calls[index];
        for advice in ["current version is 2", "Read it again"] {
            refused(&client, tool, arguments, advice).await;
        }
    }
    let change = json!({ "drawer_id": id, "expected_version": 2 });
    let edit = json!({ "drawer_id": id, "item_id": item, "expected_version": 2 });
    for (tool, arguments) in [("drawers_update", change), ("drawer_items_update", edit)] {
        refused(&client, tool, &arguments, "nothing to change").await;
    }

    let mut unknown_badge = books();
    unknown_badge["badge"] = json!("shelf");
    let mut html = books();
    html["html"] = json!("<b>");
    for (spec, reason) in [
        (unknown_badge, "must be keys of the drawer's fields"),
        (html, "unknown field `html`"),
    ] {
        let new = json!({ "name": "x", "view_spec": spec });
        refused(&client, "drawers_create", &new, reason).await;
        let change = json!({ "drawer_id": id, "expected_version": 2, "view_spec": spec });
        refused(&client, "drawers_update", &change, reason).await;
    }

    for size in [0, 51] {
        let batch = json!({ "drawer_id": id, "items": vec![json!({ "title": "Emma" }); size] });
        let reason = "between 1 and 50 items";
        refused(&client, "drawer_items_create", &batch, reason).await;
    }
    let batch = json!([{ "title": "Emma" }, { "title": "x", "fields": { "status": "Lost" } }]);
    let batch = json!({ "drawer_id": id, "items": batch });
    for reason in [
        "items[1]: `status` must be one of",
        "Nothing in this call was saved",
    ] {
        refused(&client, "drawer_items_create", &batch, reason).await;
    }
    assert_eq!(state(&family).await, before);
}

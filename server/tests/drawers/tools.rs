use mydrawers::{
    drawers::{
        files::{self, NewFile},
        items,
        model::Visibility::{Private, Shared},
        service,
    },
    storage::Storage,
};
use serde_json::{Value, json};

use crate::{
    add, books,
    common::{
        TestApp,
        family::Family,
        mcp::{Client, MEMORY_TOOLS, token},
    },
    drawer, fields,
    files::{PNG, sign_in, stored},
    state, titled,
};

const READ_TOOLS: [&str; 4] = [
    "drawer_items_list",
    "drawer_items_read",
    "drawers_list",
    "drawers_read",
];
const WRITE_TOOLS: [&str; 6] = [
    "drawer_items_create",
    "drawer_items_delete",
    "drawer_items_update",
    "drawers_create",
    "drawers_delete",
    "drawers_update",
];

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
            let message = client.refused(tool, json!({})).await;
            assert!(message.contains(reason), "{scopes} {tool}: {message}");
        }
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn the_tools_are_missing_without_the_module() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "notes")]).await;
    let token = token(&app.state.db, &app.user_id, "notes:read drawers:write").await;
    let client = Client::with_token(&app, &token);
    let names = client.tool_names().await;
    assert_eq!(names.len(), 4 + MEMORY_TOOLS.len());
    assert!(!names.iter().any(|name| name.starts_with("drawer")));
    let unknown = client.request("tools/call", json!({ "name": "drawers_list" }));
    assert_eq!(unknown.await["error"]["code"], -32602);
}

#[tokio::test]
async fn every_tool_says_what_it_does() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let response = client.request("tools/list", json!({})).await;
    let tools = response["result"]["tools"].as_array().unwrap().iter();
    let destructive = [
        "drawers_update",
        "drawers_delete",
        "drawer_items_update",
        "drawer_items_delete",
    ];
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        if !name.starts_with("drawer") {
            continue;
        }
        let hints = &tool["annotations"];
        assert_eq!(hints["readOnlyHint"], READ_TOOLS.contains(&name), "{name}");
        assert_eq!(hints["destructiveHint"], destructive.contains(&name));
        if name == "drawers_create" {
            let schema = &tool["inputSchema"];
            assert_eq!(schema["required"], json!(["name", "view_spec"]));
            let spec = &schema["properties"]["view_spec"];
            assert_eq!(spec["required"], json!(["layout"]));
            let layouts = json!(["shelf", "table", "list", "gallery"]);
            assert_eq!(spec["properties"]["layout"]["enum"], layouts);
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
        "version": 2, "web_url": book_url, "files": [],
    });
    assert_eq!(client.ok("drawer_items_update", change).await, expected);
    assert_eq!(client.ok("drawer_items_read", item.clone()).await, expected);
    let due = json!({ "drawer_id": id, "due_before": "2027-03-02" });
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

    let deleted = client.ok("drawer_items_delete", item).await;
    assert_eq!(deleted, json!({ "id": book["id"], "deleted": true }));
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

    client
        .ok("drawers_delete", json!({ "drawer_id": id }))
        .await;
    let listed = client.ok("drawers_list", json!({})).await;
    assert_eq!(listed, json!({ "drawers": [] }));
}

#[tokio::test]
async fn an_item_is_read_with_its_files_but_not_their_content() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Private).await.id;
    let item = add(&family, owner, &id, titled("Ion")).await.id;
    let storage = Storage::in_memory();
    let token = sign_in(&family, owner).await;
    for (name, content) in [("Ion.epub", &b"book"[..]), ("Ion.png", PNG)] {
        let file = NewFile::new(name, content.into());
        let uploaded = files::upload(db, &storage, owner, Some(&token), &id, &item, file).await;
        uploaded.unwrap();
    }
    let client = Client::new(&family.app, owner, "drawers:read").await;
    let arguments = json!({ "drawer_id": id, "item_id": item });
    let read = client.ok("drawer_items_read", arguments).await;
    let stored = files::list_for_item(db, owner, &item).await.unwrap();
    let expected = |index: usize, name: &str, size: usize, is_image: bool| {
        let id = &stored[index].id;
        let url = format!("http://localhost:8080/files/{id}");
        json!({
            "id": id, "name": name, "size_bytes": size, "is_image": is_image, "download_url": url,
        })
    };
    let expected = [
        expected(0, "Ion.epub", 4, false),
        expected(1, "Ion.png", PNG.len(), true),
    ];
    assert_eq!(read["files"], json!(expected));
}

#[tokio::test]
async fn deleting_also_empties_the_storage() {
    let mut family = Family::new().await;
    let storage = Storage::in_memory();
    family.app.state.storage = Some(storage.clone());
    let (db, owner) = (family.db(), &family.owner);
    let token = sign_in(&family, owner).await;
    let id = drawer(&family, owner, Private).await.id;
    let batch = ["Ion", "Emma"].map(|name| NewFile::new(name, "book".into()));
    let added =
        files::upload_to_new_items(db, &storage, owner, Some(&token), &id, batch.into()).await;
    added.unwrap();
    assert_eq!(stored(&storage), 2);

    let client = Client::new(&family.app, owner, "drawers:write").await;
    let drawer = json!({ "drawer_id": id });
    let listed = client.ok("drawer_items_list", drawer.clone()).await;
    let item = json!({ "drawer_id": id, "item_id": listed["items"][0]["id"] });
    client.ok("drawer_items_delete", item).await;
    assert_eq!(stored(&storage), 1);
    client.ok("drawers_delete", drawer).await;
    assert_eq!(stored(&storage), 0);
    let known = family.app.number("SELECT COUNT(*) FROM drawer_files").await;
    assert_eq!(known, 0);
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
        ("drawers_delete", drawer),
        ("drawer_items_read", item.clone()),
        ("drawer_items_update", retitle),
        ("drawer_items_delete", item),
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
            let message = client.refused(tool, arguments).await;
            assert!(
                message.contains("This drawer does not exist"),
                "{tool}: {message}"
            );
        }
        // Neither through a drawer that he can see.
        for (tool, arguments) in &calls(&shared, &secret)[5..] {
            let message = client.refused(tool, arguments.clone()).await;
            assert!(
                message.contains("This item does not exist"),
                "{tool}: {message}"
            );
        }
    }
    // The owner sees both, but the item is only in the first one.
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    for (tool, arguments) in &calls(&shared, &secret)[5..] {
        let message = client.refused(tool, arguments.clone()).await;
        assert!(
            message.contains("This item does not exist"),
            "{tool}: {message}"
        );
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
        let message = ion.refused(tool, arguments.clone()).await;
        assert!(message.contains("Only the owner"), "{tool}: {message}");
    }
    assert_eq!(state(&family).await, before);
    for (tool, arguments) in &calls(&id, &item)[5..] {
        ion.ok(tool, arguments.clone()).await;
    }

    let maria = Client::new(&family.app, &family.admin, "drawers:write").await;
    let unshare = json!({ "drawer_id": id, "expected_version": 1, "visibility": "private" });
    let updated = maria.ok("drawers_update", unshare).await;
    assert_eq!(updated, json!({ "id": id, "version": 2 }));
    let gone = maria.refused("drawers_read", json!({ "drawer_id": id }));
    assert!(gone.await.contains("drawers_list"));
}

#[tokio::test]
async fn bad_changes_are_refused_with_advice() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Private).await.id;
    let item = add(&family, owner, &id, titled("Ion")).await.id;
    let renamed = mydrawers::drawers::model::DrawerUpdate {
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
        let message = client.refused(tool, arguments.clone()).await;
        assert!(message.contains("current version is 2"), "{message}");
        assert!(message.contains("Read it again"), "{message}");
    }
    let (update, change) = (
        "drawers_update",
        json!({ "drawer_id": id, "expected_version": 2 }),
    );
    let edit = json!({ "drawer_id": id, "item_id": item, "expected_version": 2 });
    for (tool, arguments) in [(update, change), ("drawer_items_update", edit)] {
        let message = client.refused(tool, arguments).await;
        assert!(message.contains("nothing to change"), "{message}");
    }

    let mut unknown_badge = books();
    unknown_badge["badge"] = json!("shelf");
    let mut html = books();
    html["html"] = json!("<b>");
    for (spec, reason) in [
        (unknown_badge, "must be keys of the drawer's fields"),
        (html, "unknown field `html`"),
        (
            json!({ "layout": "carousel" }),
            "unknown variant `carousel`",
        ),
        (json!({}), "missing field `layout`"),
    ] {
        let new = json!({ "name": "x", "view_spec": spec });
        let message = client.refused("drawers_create", new).await;
        assert!(message.contains(reason), "{message}");
        let change = json!({ "drawer_id": id, "expected_version": 2, "view_spec": spec });
        let message = client.refused("drawers_update", change).await;
        assert!(message.contains(reason), "{message}");
    }

    for size in [0, 51] {
        let batch = json!({ "drawer_id": id, "items": vec![json!({ "title": "Emma" }); size] });
        let message = client.refused("drawer_items_create", batch).await;
        assert!(message.contains("between 1 and 50 items"), "{message}");
    }
    let batch = json!([{ "title": "Emma" }, { "title": "x", "fields": { "status": "Lost" } }]);
    let batch = json!({ "drawer_id": id, "items": batch });
    let message = client.refused("drawer_items_create", batch).await;
    assert!(
        message.contains("items[1]: `status` must be one of"),
        "{message}"
    );
    assert!(
        message.contains("Nothing in this call was saved"),
        "{message}"
    );
    assert_eq!(state(&family).await, before);
}

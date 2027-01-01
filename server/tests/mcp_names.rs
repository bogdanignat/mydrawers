//! An account made without a name has its email address as one. No tool sends such an address.

mod common;

use common::{
    drawers::{add, new_drawer, titled},
    family::Family,
    mcp::Client,
};
use mydrawers::{
    auth::session,
    drawers::{
        files::{self, NewFile, Via},
        items,
        model::Visibility::Shared,
    },
    storage::Storage,
};
use rmcp::serde_json::{Value, from_value, json};

const ALL: &str = "notes:write tasks:write drawers:write";

/// Everything that a tool returns, also as text.
async fn called(client: &Client<'_>, tool: &str, arguments: Value) -> Value {
    let result = client.call(tool, arguments).await;
    assert_eq!(result["isError"], false, "{tool}: {result}");
    assert!(!result.to_string().contains("@example.com"), "{result}");
    result["structuredContent"].clone()
}

/// Ana and Ion have only an email address, and so has the app of Ana.
async fn family_without_names() -> Family {
    let mut family = Family::new().await;
    family.app.execute("UPDATE users SET name = email").await;
    for actor in [&mut family.owner, &mut family.member] {
        actor.user.name = actor.user.email.clone();
        actor.label = actor.user.email.clone();
    }
    family
}

async fn clients(family: &Family) -> [Client<'_>; 2] {
    let ana = Client::new(&family.app, &family.owner, ALL).await;
    let ion = Client::new(&family.app, &family.member, ALL).await;
    let rename = "UPDATE mcp_tokens SET name = 'App ana@example.com'";
    family.app.execute(rename).await;
    [ana, ion]
}

#[tokio::test]
async fn notes_and_their_resources_have_no_address() {
    let family = family_without_names().await;
    let [ana, ion] = clients(&family).await;
    let old = family.note("Old", "text", Shared).await.info.id;
    let new = json!({ "title": "Plan", "content": "text", "visibility": "shared" });
    let note = called(&ana, "notes_create", new).await;
    assert_eq!(
        (&note["owner"], &note["last_changed_by"]),
        (&json!("ana"), &json!("App ana"))
    );
    let listed = called(&ion, "notes_list", json!({})).await;
    assert_eq!(listed["notes"][1]["last_changed_by"], "ana");
    called(&ion, "notes_search", json!({ "query": "text" })).await;
    called(&ion, "notes_read", json!({ "id": old })).await;
    let resources = ion.request("resources/list", json!({})).await;
    let note = &resources["result"]["resources"][0];
    assert_eq!(note["description"], "Note of ana", "{resources}");
}

#[tokio::test]
async fn tasks_and_the_inbox_have_no_address() {
    let family = family_without_names().await;
    let [ana, ion] = clients(&family).await;
    let member = &family.member.user.id;
    let new = json!({ "name": "Shopping", "visibility": "shared" });
    let list = called(&ana, "lists_create", new).await;
    assert_eq!(
        (&list["owner"], &list["last_changed_by"]),
        (&json!("ana"), &json!("ana"))
    );
    let task = json!({ "title": "Milk", "due_on": "2027-01-04", "assigned_to": member });
    let tasks = json!({ "list_id": list["id"], "tasks": [task] });
    let created = called(&ana, "tasks_create", tasks).await;
    let task = &created["tasks"][0];
    assert_eq!(task["assigned_to"], json!({ "id": member, "name": "ion" }));

    let zone = json!({ "timezone": "Europe/Bucharest" });
    let profile = called(&ion, "profile_update", zone).await;
    assert_eq!(profile["name"], "ion");
    let inbox = called(&ion, "inbox_read", json!({})).await;
    assert_eq!(inbox["items"][0]["caused_by"], "ana", "{inbox}");
    let day = json!({ "from": "2027-01-04", "to": "2027-01-04" });
    let agenda = called(&ion, "agenda_read", day).await;
    assert_eq!(agenda["entries"][0]["assigned_to"]["name"], "ion");
    let done = json!({ "ids": [task["id"]] });
    let done = called(&ion, "tasks_complete", done).await;
    assert_eq!(done["tasks"][0]["completed_by"], "ion", "{done}");
    called(&ana, "lists_list", json!({})).await;
    called(&ana, "members_list", json!({})).await;
    assert_eq!(called(&ana, "profile_read", json!({})).await["name"], "ana");
}

#[tokio::test]
async fn drawers_have_no_address() {
    let family = family_without_names().await;
    let (db, owner) = (family.db(), &family.owner);
    let spec = from_value(json!({ "layout": "list" })).unwrap();
    let drawer = new_drawer(&family, owner, Shared, spec).await.id;
    let item = add(&family, owner, &drawer, titled("Car")).await.id;
    let changed = items::update(db, owner, &item, 1, titled("Our car")).await;
    changed.unwrap();
    let session = session::create(db, &owner.user.id, None).await.unwrap();
    let session = session.unwrap();
    let (via, file) = (
        Via::Browser(Some(session.expose())),
        NewFile::new("car.pdf", "content".into()),
    );
    let storage = Storage::in_memory();
    let file = files::upload(db, &storage, owner, via, &drawer, &item, file);
    let Ok(file) = file.await else {
        panic!("the file was not added");
    };

    let [ana, ion] = clients(&family).await;
    let listed = called(&ion, "drawers_list", json!({})).await;
    assert_eq!(listed["drawers"][0]["owner_name"], "ana");
    let people = called(&ion, "drawer_people_list", json!({})).await;
    assert_eq!(people["people"][1]["name"], "ion");
    let place = json!({ "drawer_id": drawer, "item_id": item });
    let with = |more: Value| {
        let mut call = place.clone();
        let more = more.as_object().unwrap().clone();
        call.as_object_mut().unwrap().extend(more);
        call
    };
    let comment = called(&ana, "drawer_comments_add", with(json!({ "text": "x" }))).await;
    assert_eq!(
        (&comment["author"], &comment["app"]),
        (&json!("ana"), &json!("App ana"))
    );
    called(&ion, "drawer_items_read", place.clone()).await;
    let history = called(&ion, "drawer_items_history", place.clone()).await;
    assert_eq!(history["revisions"][0]["replaced_by"], "ana", "{history}");
    let first = called(&ion, "drawer_items_history", with(json!({ "version": 1 }))).await;
    assert_eq!(first["revision"]["replaced_by"], "ana", "{first}");

    let text = with(json!({ "file_id": file.id, "text": "Text" }));
    called(&ana, "drawer_files_text_write", text).await;
    let read = with(json!({ "file_id": file.id }));
    let read = ion.call("drawer_files_text_read", read).await;
    let about = read["content"][0]["text"].as_str().unwrap();
    assert!(about.contains(r#""written_by":"App ana""#), "{about}");

    // `shared_with` is only for a private drawer.
    let share = json!({
        "drawer_id": drawer, "expected_version": 1, "visibility": "private",
        "member_ids": [family.member.user.id],
    });
    called(&ana, "drawers_update", share).await;
    let shared = called(&ion, "drawers_read", json!({ "drawer_id": drawer })).await;
    assert_eq!(shared["shared_with"][0]["name"], "ion", "{shared}");
}

use mydrawers::drawers::model::Visibility::Shared;
use serde_json::{Value, json};

use crate::{
    add,
    common::{family::Family, mcp::Client},
    drawer, titled,
};

#[tokio::test]
async fn members_talk_about_an_item_through_the_tools() {
    let family = Family::new().await;
    let id = drawer(&family, &family.owner, Shared).await.id;
    let item = add(&family, &family.owner, &id, titled("Ion")).await.id;
    let place = json!({ "drawer_id": id, "item_id": item });
    let with = |key: &str, value: Value| {
        let mut call = place.clone();
        call[key] = value;
        call
    };
    let ion = Client::new(&family.app, &family.member, "drawers:write").await;
    let ana = Client::new(&family.app, &family.owner, "drawers:write").await;

    let text = "<b>Great</b>\nRead it";
    let new = with("text", json!(text));
    let added = ion.ok("drawer_comments_add", new).await;
    let expected = json!({
        "id": added["id"], "text": text, "author": "Ion", "app": "Assistant",
        "created_at": added["created_at"], "can_delete": true,
    });
    assert_eq!(added, expected);
    // Written in the web app, so without the name of an app.
    let from_web = "INSERT INTO drawer_comments
            (id, item_id, actor_type, actor_id, actor_label, text, created_at)
        SELECT '0193f5a0-7c1e-7b52-8a4e-3f2d1c0b9a87', drawer_items.id, 'user', owner_id, 'Ana',
            'Old', 1
        FROM drawer_items JOIN drawers ON drawers.id = drawer_id";
    family.app.execute(from_web).await;
    let old = json!({
        "id": "0193f5a0-7c1e-7b52-8a4e-3f2d1c0b9a87", "text": "Old", "author": "Ana",
        "created_at": "1970-01-01T00:00:01Z", "can_delete": false,
    });

    let one = with("limit", json!(1));
    let first = ion.ok("drawer_comments_list", one).await;
    assert_eq!(first["comments"], json!([added]));
    let next = with("cursor", first["next_cursor"].clone());
    let last = ion.ok("drawer_comments_list", next).await;
    assert_eq!(last, json!({ "comments": [old] }));

    for _ in 0..10 {
        let more = with("text", json!("x"));
        ion.ok("drawer_comments_add", more).await;
    }
    let read = ion.ok("drawer_items_read", place.clone()).await;
    assert_eq!(read["comment_count"], 12);
    let newest = read["comments"].as_array().unwrap();
    assert_eq!(newest.len(), 10);
    assert!(newest.iter().all(|comment| comment["text"] != text));
    // A comment is not a change of its item.
    assert_eq!(read["version"], 1);

    // The owner of the drawer deletes the one of a member.
    let delete = with("comment_id", added["id"].clone());
    let deleted = ana.ok("drawer_comments_delete", delete).await;
    assert_eq!(deleted, json!({ "id": added["id"] }));
}

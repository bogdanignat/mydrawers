use mydrawers::drawers::model::Visibility::{Private, Shared};
use serde_json::{Value, json};

use crate::{
    add,
    common::{family::Family, mcp::Client},
    drawer, state, titled,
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
        let longest = with("text", json!("ș".repeat(4000)));
        ion.ok("drawer_comments_add", longest).await;
    }
    let read = ion.ok("drawer_items_read", place.clone()).await;
    assert_eq!(read["comment_count"], 12);
    let newest = read["comments"].as_array().unwrap();
    assert_eq!(newest.len(), 10);
    assert!(newest.iter().all(|comment| comment["text"] != text));
    assert_eq!(read["title"], "Ion");
    assert_eq!(read["version"], 1);

    let before = state(&family).await;
    let too_long = with("text", json!("ș".repeat(4001)));
    let of_ana = with("comment_id", old["id"].clone());
    let unknown = with("comment_id", json!("x"));
    let bad_cursor = with("cursor", json!("x"));
    for (tool, arguments, reason) in [
        ("drawer_comments_add", too_long, "between 1 and 4000"),
        ("drawer_comments_delete", of_ana, "the author of a comment"),
        ("drawer_comments_delete", unknown, "drawer_comments_list"),
        ("drawer_comments_list", bad_cursor, "cursor is not valid"),
    ] {
        let refused = ion.refused(tool, arguments).await;
        assert!(refused.contains(reason), "{tool}: {refused}");
    }
    assert_eq!(state(&family).await, before);

    // The owner of the drawer deletes the one of a member.
    let delete = with("comment_id", added["id"].clone());
    let deleted = ana.ok("drawer_comments_delete", delete).await;
    assert_eq!(deleted, json!({ "id": added["id"] }));
    let read = ana.ok("drawer_items_read", place.clone()).await;
    assert_eq!(read["comment_count"], 11);
}

#[tokio::test]
async fn comments_in_private_drawers_of_others_do_not_exist() {
    let family = Family::new().await;
    let id = drawer(&family, &family.owner, Private).await.id;
    let item = add(&family, &family.owner, &id, titled("Ion")).await.id;
    let place = json!({ "drawer_id": id, "item_id": item });
    let new = json!({ "drawer_id": id, "item_id": item, "text": "x" });
    let one = json!({ "drawer_id": id, "item_id": item, "comment_id": "x" });
    let before = state(&family).await;
    for actor in [&family.member, &family.admin] {
        let client = Client::new(&family.app, actor, "drawers:write").await;
        for (tool, arguments) in [
            ("drawer_comments_list", &place),
            ("drawer_comments_add", &new),
            ("drawer_comments_delete", &one),
        ] {
            let refused = client.refused(tool, arguments.clone()).await;
            let reason = "This drawer does not exist.";
            assert!(refused.starts_with(reason), "{tool}: {refused}");
        }
    }
    assert_eq!(state(&family).await, before);
}

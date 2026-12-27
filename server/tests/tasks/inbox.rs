use mydrawers::{
    db::now,
    tasks::{
        inbox::{self, Item, Kind},
        lists,
        model::{
            Actor, TaskUpdate,
            Visibility::{Private, Shared},
        },
        service,
        status::{self, Change},
    },
};
use rmcp::serde_json::json;

use crate::{
    common::{family::Family, mcp::Client},
    helpers::{add, assigned, new_list, titled},
};

async fn read(family: &Family, actor: &Actor) -> Vec<Item> {
    let inbox = inbox::read(family.db(), actor, None, now()).await;
    inbox.unwrap().items
}

async fn acknowledge(family: &Family, actor: &Actor, item: &Item) {
    let ids = [item.id.clone()];
    let done = inbox::acknowledge(family.db(), actor, &ids).await;
    done.unwrap();
}

#[tokio::test]
async fn a_shared_shopping_list_is_announced_until_it_is_confirmed() {
    let family = Family::new().await;
    let ana = Client::new(&family.app, &family.owner, "tasks:write").await;
    let ion = Client::new(&family.app, &family.member, "tasks:write").await;
    let maria = Client::new(&family.app, &family.admin, "tasks:write").await;
    let new = json!({ "name": "Shopping", "visibility": "shared", "items": ["Milk"] });
    let list = ana.ok("lists_create", new).await;
    ana.ok("lists_create", json!({ "name": "Secret" })).await;

    assert_eq!(ana.ok("inbox_read", json!({})).await["items"], json!([]));
    let inbox = ion.ok("inbox_read", json!({})).await;
    // He has no time zone.
    assert!(inbox["now"].as_str().unwrap().ends_with('Z'), "{inbox}");
    let item = &inbox["items"][0];
    let expected = json!([{
        "id": item["id"], "kind": "list_shared", "at": item["at"], "list_id": list["id"],
        "list": "Shopping", "caused_by": "Ana",
    }]);
    assert_eq!(inbox["items"], expected);

    let ids = json!({ "ids": [item["id"]] });
    let reader = Client::new(&family.app, &family.member, "tasks:read").await;
    let refused = reader.refused("inbox_acknowledge", ids.clone()).await;
    assert!(refused.contains("can only read tasks"), "{refused}");
    let still = reader.ok("inbox_read", json!({})).await;
    assert_eq!(still["items"], expected);

    // One that is not his looks the same as one that does not exist.
    let theirs = maria.ok("inbox_read", json!({})).await["items"][0]["id"].clone();
    let others = json!({ "ids": [theirs, "missing"] });
    let none = ion.ok("inbox_acknowledge", others).await;
    assert_eq!(none, json!({ "ids": [] }));
    let mixed = json!({ "ids": [theirs, item["id"], "missing"] });
    for _ in 0..2 {
        let confirmed = ion.ok("inbox_acknowledge", mixed.clone()).await;
        assert_eq!(confirmed, ids);
    }
    // In all his apps, and only for him.
    let left = reader.ok("inbox_read", json!({})).await;
    assert_eq!(left["items"], json!([]));
    let left = maria.ok("inbox_read", json!({})).await;
    assert_eq!(left["items"][0]["id"], theirs);
    let too_many = json!({ "ids": vec!["x"; 51] });
    let refused = ion.refused("inbox_acknowledge", too_many).await;
    assert!(refused.contains("between 1 and 50"), "{refused}");
}

#[tokio::test]
async fn one_item_can_be_read_by_its_id() {
    let family = Family::new().await;
    let list = new_list(&family, Shared, &[]).await.id;
    let milk = assigned(titled("Milk"), &family.member);
    add(&family, &family.owner, &list, milk).await;
    let ion = Client::new(&family.app, &family.member, "tasks:write").await;
    let maria = Client::new(&family.app, &family.admin, "tasks:read").await;
    let all = ion.ok("inbox_read", json!({ "id": null })).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 2);
    let shared = &all["items"][1];
    let only = json!({ "id": shared["id"] });
    let one = ion.ok("inbox_read", only.clone()).await;
    assert_eq!(one["items"], json!([shared]));

    let nothing = json!([]);
    let theirs = maria.ok("inbox_read", only.clone()).await;
    assert_eq!(theirs["items"], nothing);
    let missing = ion.ok("inbox_read", json!({ "id": "missing" })).await;
    assert_eq!(missing["items"], nothing);
    let hide = "UPDATE task_lists SET visibility = 'private'";
    family.app.execute(hide).await;
    assert_eq!(ion.ok("inbox_read", only.clone()).await["items"], nothing);
    let show = "UPDATE task_lists SET visibility = 'shared'";
    family.app.execute(show).await;
    let ids = json!({ "ids": [shared["id"]] });
    ion.ok("inbox_acknowledge", ids).await;
    assert_eq!(ion.ok("inbox_read", only).await["items"], nothing);
}

#[tokio::test]
async fn a_task_can_be_done_before_the_inbox_is_confirmed() {
    let family = Family::new().await;
    let list = new_list(&family, Shared, &[]).await.id;
    let milk = assigned(titled("Milk"), &family.member);
    let milk = add(&family, &family.owner, &list, milk).await;
    let ion = Client::new(&family.app, &family.member, "tasks:write").await;
    let inbox = ion.ok("inbox_read", json!({})).await;
    let (assigned, shared) = (&inbox["items"][0]["id"], &inbox["items"][1]["id"]);
    ion.ok("tasks_complete", json!({ "ids": [milk] })).await;
    let both = json!({ "ids": [assigned, shared] });
    let confirmed = ion.ok("inbox_acknowledge", both).await;
    assert_eq!(confirmed, json!({ "ids": [shared] }));
    assert_eq!(ion.ok("inbox_read", json!({})).await["items"], json!([]));
}

#[tokio::test]
async fn the_newest_are_shown_when_there_are_too_many() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let list = new_list(&family, Private, &[]).await.id;
    lists::set_visibility(db, owner, &list, 1, Shared)
        .await
        .unwrap();
    for batch in 0..2 {
        let new = (0..50).map(|n| assigned(titled(&format!("{batch} {n}")), member));
        service::create(db, owner, &list, new.collect())
            .await
            .unwrap();
    }
    // Together with the shared list there are 101.
    let inbox = inbox::read(db, member, None, now()).await.unwrap();
    assert_eq!((inbox.items.len(), inbox.truncated), (100, true));
    assert_eq!(inbox.items[0].task.as_ref().unwrap().title, "1 49");
    assert!(
        inbox
            .items
            .iter()
            .all(|item| item.kind == Kind::TaskAssigned)
    );
    acknowledge(&family, member, &inbox.items[0]).await;
    let inbox = inbox::read(db, member, None, now()).await.unwrap();
    assert_eq!((inbox.items.len(), inbox.truncated), (100, false));
    assert_eq!(inbox.items[99].kind, Kind::ListShared);
}

#[tokio::test]
async fn sharing_again_is_announced_again() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let list = new_list(&family, Private, &[]).await.id;
    assert!(read(&family, member).await.is_empty());
    for version in [1, 3] {
        let shared = lists::set_visibility(db, owner, &list, version, Shared).await;
        shared.unwrap();
        let items = read(&family, member).await;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, Kind::ListShared);
        if version == 1 {
            acknowledge(&family, member, &items[0]).await;
        }
        let private = lists::set_visibility(db, owner, &list, version + 1, Private).await;
        private.unwrap();
        for actor in [member, &family.admin] {
            assert!(read(&family, actor).await.is_empty());
        }
    }
    assert!(read(&family, owner).await.is_empty());
}

#[tokio::test]
async fn the_new_assignee_is_told_unless_he_did_it_himself() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let (member, admin) = (&family.member, &family.admin);
    let list = new_list(&family, Private, &[]).await.id;
    lists::set_visibility(db, owner, &list, 1, Shared)
        .await
        .unwrap();
    for actor in [member, admin] {
        let shared = read(&family, actor).await.remove(0);
        acknowledge(&family, actor, &shared).await;
    }

    add(&family, member, &list, assigned(titled("His own"), member)).await;
    let id = add(&family, owner, &list, assigned(titled("Milk"), member)).await;
    let items = read(&family, member).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, Kind::TaskAssigned);
    assert_eq!(items[0].caused_by_name.as_deref(), Some("Ana"));
    assert_eq!(items[0].task.as_ref().unwrap().title, "Milk");

    let give = async |version, actor: &Actor| {
        let update = assigned(TaskUpdate::default(), actor);
        service::update(db, owner, &id, version, update)
            .await
            .unwrap();
    };
    give(1, admin).await;
    assert!(read(&family, member).await.is_empty());
    acknowledge(&family, admin, &read(&family, admin).await[0]).await;
    give(2, member).await;
    assert_eq!(read(&family, member).await.len(), 1);
    // Again, although he had confirmed the first time.
    give(3, admin).await;
    assert_eq!(read(&family, admin).await.len(), 1);
    status::change(db, member, &[id], Change::Complete)
        .await
        .unwrap();
    assert!(read(&family, admin).await.is_empty());
}

#[tokio::test]
async fn what_the_user_can_no_longer_see_is_not_shown() {
    let family = Family::new().await;
    let member = &family.member;
    let list = new_list(&family, Shared, &[]).await.id;
    let new = assigned(titled("Milk"), member);
    add(&family, &family.owner, &list, new).await;
    // Behind the back of the services, so the items are still there.
    for (hide, show, left) in [
        (
            "UPDATE task_lists SET visibility = 'private' WHERE visibility = 'shared'",
            "UPDATE task_lists SET visibility = 'shared' WHERE visibility = 'private'",
            0,
        ),
        (
            "UPDATE task_lists SET archived_at = 1 WHERE archived_at IS NULL",
            "UPDATE task_lists SET archived_at = NULL WHERE archived_at = 1",
            0,
        ),
        (
            "UPDATE tasks SET deleted_at = 1 WHERE deleted_at IS NULL",
            "UPDATE tasks SET deleted_at = NULL WHERE deleted_at = 1",
            1,
        ),
    ] {
        assert_eq!(read(&family, member).await.len(), 2);
        family.app.execute(hide).await;
        assert_eq!(read(&family, member).await.len(), left, "{hide}");
        family.app.execute(show).await;
    }
}

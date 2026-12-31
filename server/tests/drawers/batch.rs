//! Changing many items at once and bringing back what they had, all or none.

use mydrawers::{
    drawers::{
        Error, Result,
        batch::{self, BatchItemUpdate, RevertItem, UpdatedBatchItem},
        items,
        model::{
            Actor, DrawerUpdate, Item, ItemUpdate,
            Visibility::{Private, Shared},
        },
        revisions, service,
    },
    repo::members,
};
use serde_json::{Value, json};

use crate::{
    add, books,
    common::{
        drawers::share_with,
        family::{Family, through_mcp},
        mcp::Client,
    },
    drawer, fields, outcome, spec, state, titled,
};

const UPDATE: &str = "drawer_items_batch_update";
const REVERT: &str = "drawer_items_revert";

fn change(item: &Item, update: ItemUpdate) -> BatchItemUpdate {
    BatchItemUpdate {
        item_id: item.id.clone(),
        expected_version: item.version,
        update,
    }
}

fn back(item: &Item, version: i64) -> RevertItem {
    RevertItem {
        item_id: item.id.clone(),
        version,
        expected_version: item.version,
    }
}

/// What undoes these changes.
fn undo(done: &[UpdatedBatchItem]) -> Vec<RevertItem> {
    let done = done.iter().filter(|one| one.changed);
    done.map(|one| back(&one.item, one.previous_version))
        .collect()
}

fn due(day: &str, remind_days_before: Option<i64>) -> ItemUpdate {
    ItemUpdate {
        due_on: Some(day.to_owned()),
        remind_days_before: Some(remind_days_before),
        ..ItemUpdate::default()
    }
}

async fn add_many(family: &Family, drawer: &str, count: usize) -> Vec<Item> {
    let new = (0..count).map(|number| ItemUpdate {
        notes: Some(format!("Note {number}")),
        ..titled(&format!("Book {number}"))
    });
    let created = items::create(family.db(), &family.owner, drawer, new.collect()).await;
    created.unwrap()
}

/// The versions of the revisions that the owner sees.
async fn versions(family: &Family, drawer: &str, item: &Item) -> Vec<i64> {
    let listed = revisions::list(family.db(), &family.owner, drawer, &item.id).await;
    let listed = listed.unwrap().into_iter();
    listed.map(|revision| revision.version).collect()
}

async fn update_drawer(family: &Family, drawer: &str, update: DrawerUpdate) {
    let updated = service::update(family.db(), &family.owner, drawer, 1, update).await;
    updated.unwrap();
}

/// Checks that the entry at `index` was refused.
fn refused_at<T>(result: Result<T>, index: usize, expected: &str) {
    match &result {
        Err(Error::At {
            list, index: at, ..
        }) => assert_eq!((*list, *at), ("items", index)),
        Err(error) => panic!("{error:?}"),
        Ok(_) => panic!("not refused"),
    }
    assert_eq!(outcome(result), expected);
}

#[tokio::test]
async fn a_batch_changes_items_and_skips_what_is_the_same() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let app = through_mcp(owner);
    let drawer = drawer(&family, owner, Private).await.id;
    let old = add_many(&family, &drawer, 50).await;

    let updates = old.iter().map(|item| match item.content.title.as_str() {
        "Book 1" => change(item, titled("Book 1")),
        _ => change(item, fields(&[("author", "Austen")])),
    });
    let done = batch::update_items(db, &app, &drawer, updates.collect()).await;
    let done = done.unwrap();
    assert_eq!(done.len(), 50);
    for (index, (old, new)) in old.iter().zip(&done).enumerate() {
        let changed = index != 1;
        let version = if changed { 2 } else { 1 };
        assert_eq!((&new.item.id, new.previous_version), (&old.id, 1));
        assert_eq!((new.changed, new.item.version), (changed, version));
        assert_eq!(new.item.content.notes, old.content.notes);
        let author = new.item.content.fields.0.get("author");
        assert_eq!(author.is_some(), changed);
        let kept = if changed { &[1][..] } else { &[] };
        assert_eq!(versions(&family, &drawer, old).await, kept);
    }
    assert_eq!(done[0].item.last_actor, app);
    assert_eq!(done[1].item.last_actor, *owner);

    let one = vec![change(&done[0].item, titled("Emma"))];
    let one = batch::update_items(db, owner, &drawer, one).await.unwrap();
    assert_eq!((one[0].previous_version, one[0].item.version), (2, 3));
}

#[tokio::test]
async fn a_refused_entry_leaves_the_whole_batch_unwritten() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let own = drawer(&family, owner, Private).await.id;
    let other = drawer(&family, owner, Private).await.id;
    let foreign = add(&family, owner, &other, titled("Elsewhere")).await;
    let new = add_many(&family, &own, 2).await;
    let updates = new
        .iter()
        .map(|item| change(item, titled("Emma")))
        .collect();
    let done = batch::update_items(db, owner, &own, updates).await.unwrap();
    let (first, second) = (&done[0].item, &done[1].item);
    let stale = Item {
        version: 1,
        ..second.clone()
    };
    let before = state(&family).await;

    let bad_field = || fields(&[("status", "Lost")]);
    for (entry, expected) in [
        (change(&stale, titled("x")), "conflict"),
        (change(&foreign, titled("x")), "not found"),
        (change(second, bad_field()), "invalid"),
        (change(second, due("2027-02-30", None)), "invalid"),
        (change(first, titled("y")), "invalid"),
    ] {
        let updates = vec![change(first, titled("x")), entry];
        refused_at(
            batch::update_items(db, owner, &own, updates).await,
            1,
            expected,
        );
    }
    for (entry, expected) in [
        (back(&stale, 1), "conflict"),
        (back(&foreign, 1), "not found"),
        // The current version is not a revision.
        (back(second, 2), "not found"),
        (back(second, 99), "not found"),
        (back(first, 1), "invalid"),
    ] {
        let requests = vec![back(first, 1), entry];
        refused_at(
            batch::revert_items(db, owner, &own, requests).await,
            1,
            expected,
        );
    }
    for count in [0, 51] {
        let updates = (0..count).map(|_| change(first, titled("x")));
        let updated = batch::update_items(db, owner, &own, updates.collect()).await;
        assert!(matches!(updated, Err(Error::Invalid(_))), "{count}");
        let requests = (0..count).map(|_| back(first, 1));
        let reverted = batch::revert_items(db, owner, &own, requests.collect()).await;
        assert!(matches!(reverted, Err(Error::Invalid(_))), "{count}");
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_batch_can_be_undone_and_so_can_the_undo() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let drawer = drawer(&family, owner, Private).await.id;
    let old = add_many(&family, &drawer, 3).await;
    let updates = old.iter().map(|item| ItemUpdate {
        notes: Some(String::new()),
        due_on: Some("2099-03-01".to_owned()),
        title: Some(format!("New {}", item.content.title)),
        ..fields(&[("author", "Austen")])
    });
    let updates = old.iter().zip(updates);
    let updates = updates.map(|(item, update)| change(item, update)).collect();
    let done = batch::update_items(db, owner, &drawer, updates).await;
    let done = done.unwrap();

    let undone = batch::revert_items(db, owner, &drawer, undo(&done)).await;
    let undone = undone.unwrap();
    for (undone, old) in undone.iter().zip(&old) {
        assert_eq!(undone.item.content, old.content);
        assert_eq!((undone.previous_version, undone.item.version), (2, 3));
        assert!(undone.changed);
        assert_eq!(versions(&family, &drawer, old).await, [2, 1]);
    }
    let redone = batch::revert_items(db, owner, &drawer, undo(&undone)).await;
    let redone = redone.unwrap();
    assert_eq!(redone.len(), 3);
    for (redone, done) in redone.iter().zip(&done) {
        assert_eq!(redone.item.content, done.item.content);
        assert_eq!(redone.item.version, 4);
    }

    // One alone, and then again although it already has that content.
    let one = vec![back(&redone[0].item, 1)];
    let one = batch::revert_items(db, owner, &drawer, one).await.unwrap();
    assert_eq!(one[0].item.content, old[0].content);
    let before = state(&family).await;
    let same = vec![back(&one[0].item, 1)];
    let same = batch::revert_items(db, owner, &drawer, same).await.unwrap();
    assert!(!same[0].changed);
    assert_eq!((same[0].previous_version, same[0].item.version), (5, 5));
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn old_values_come_back_after_the_fields_of_the_drawer_have_changed() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let drawer = drawer(&family, owner, Private).await.id;
    let new = ItemUpdate {
        title: Some("Ion".to_owned()),
        ..fields(&[("pages", "400"), ("status", "To read")])
    };
    let old = add(&family, owner, &drawer, new).await;
    let updates = vec![change(&old, fields(&[("pages", ""), ("status", "Read")]))];
    let done = batch::update_items(db, owner, &drawer, updates).await;
    let done = done.unwrap();

    // Without the field `pages` and the choice `To read`.
    let mut view_spec = books();
    view_spec["fields"][3]["choices"] = json!(["Read"]);
    view_spec["fields"].as_array_mut().unwrap().remove(1);
    view_spec["columns"] = json!([]);
    let look = DrawerUpdate {
        view_spec: Some(spec(view_spec)),
        ..DrawerUpdate::default()
    };
    update_drawer(&family, &drawer, look).await;
    for gone in [("pages", "400"), ("status", "To read")] {
        let updates = vec![change(&done[0].item, fields(&[gone]))];
        let refused = batch::update_items(db, owner, &drawer, updates).await;
        refused_at(refused, 0, "invalid");
    }

    let undone = batch::revert_items(db, owner, &drawer, undo(&done)).await;
    let undone = &undone.unwrap()[0].item;
    assert_eq!(undone.content, old.content);
    // It can still be changed.
    let updates = vec![change(undone, titled("Emma"))];
    let renamed = batch::update_items(db, owner, &drawer, updates).await;
    let renamed = &renamed.unwrap()[0].item;
    assert_eq!(renamed.content.fields, old.content.fields);
}

#[tokio::test]
async fn a_reminder_comes_back_and_goes_away_with_its_revision() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let drawer = drawer(&family, owner, Private).await.id;
    let item = add(&family, owner, &drawer, titled("Atlas")).await;
    let update = async |item: &Item, update| {
        let updates = vec![change(item, update)];
        let done = batch::update_items(db, owner, &drawer, updates).await;
        done.unwrap().remove(0).item
    };
    let revert = async |item: &Item, version| {
        let done = batch::revert_items(db, owner, &drawer, vec![back(item, version)]).await;
        done.unwrap().remove(0).item
    };
    let long_ago = async || {
        let sql = "UPDATE drawer_items SET remind_since = 5 WHERE remind_since IS NOT NULL";
        family.app.execute(sql).await;
    };

    let item = update(&item, due("2099-03-01", Some(7))).await;
    assert!(item.remind_since.is_some());
    long_ago().await;
    // Only another title: the reminder still counts from when it was set.
    let item = update(&item, titled("Map")).await;
    assert_eq!(item.remind_since, Some(5));
    let item = revert(&item, 2).await;
    assert_eq!(
        (&*item.content.title, item.remind_since),
        ("Atlas", Some(5))
    );

    let item = revert(&item, 1).await;
    assert_eq!(
        (&item.content.due_on, item.content.remind_days_before),
        (&None, None)
    );
    assert_eq!(item.remind_since, None);
    let item = revert(&item, 2).await;
    assert_eq!(item.content.due_on.as_deref(), Some("2099-03-01"));
    assert_eq!(item.content.remind_days_before, Some(7));
    assert!(item.remind_since > Some(5));

    // Another date is another reminder.
    let version = item.version;
    let item = update(&item, due("2099-04-01", Some(7))).await;
    long_ago().await;
    let item = revert(&item, version).await;
    assert_eq!(item.content.due_on.as_deref(), Some("2099-03-01"));
    assert!(item.remind_since > Some(5));
}

#[tokio::test]
async fn only_what_the_actor_sees_can_be_changed_or_brought_back() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let drawer = drawer(&family, owner, Private).await.id;
    let old = add_many(&family, &drawer, 2).await;
    let updates = old.iter().map(|item| change(item, titled("Ion"))).collect();
    let done = batch::update_items(db, owner, &drawer, updates).await;
    let done = done.unwrap();
    let item = &done[0].item;
    let attempt = async |actor: &Actor| {
        let updates = vec![change(item, titled("x"))];
        let updated = batch::update_items(db, actor, &drawer, updates).await;
        let reverted = batch::revert_items(db, actor, &drawer, undo(&done)).await;
        (updated.map(drop), reverted.map(drop))
    };

    let before = state(&family).await;
    for actor in [member, &family.admin] {
        let (updated, reverted) = attempt(actor).await;
        for refused in [updated, reverted] {
            assert!(matches!(refused, Err(Error::NotFound("drawer"))));
        }
    }
    assert_eq!(state(&family).await, before);

    let share = DrawerUpdate {
        visibility: Some(Shared),
        ..DrawerUpdate::default()
    };
    update_drawer(&family, &drawer, share).await;
    let before = state(&family).await;
    // What was replaced before sharing does not exist for the others.
    match batch::revert_items(db, member, &drawer, undo(&done)).await {
        Err(Error::At {
            index: 0, error, ..
        }) => {
            assert!(matches!(*error, Error::NotFound("revision")), "{error:?}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(state(&family).await, before);
    let undone = batch::revert_items(db, owner, &drawer, undo(&done)).await;
    assert_eq!(undone.unwrap()[0].item.content, old[0].content);

    assert!(members::disable(db, &member.user.id).await.unwrap());
    let before = state(&family).await;
    let (updated, reverted) = attempt(member).await;
    assert_eq!(
        (outcome(updated), outcome(reverted)),
        ("forbidden", "forbidden")
    );
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_member_undoes_what_he_changed_after_sharing() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let drawer = drawer(&family, owner, Private).await.id;
    let old = add_many(&family, &drawer, 2).await;
    share_with(&family, &drawer, &[member]).await;
    // What is replaced in the second of sharing is hidden from him.
    let earlier = "UPDATE drawers SET history_from = history_from - 10";
    family.app.execute(earlier).await;

    let updates = old.iter().map(|item| change(item, titled("Emma")));
    let done = batch::update_items(db, member, &drawer, updates.collect()).await;
    let done = done.unwrap();
    assert!(done.iter().all(|one| one.item.last_actor == *member));

    let app = through_mcp(member);
    let undone = batch::revert_items(db, &app, &drawer, undo(&done)).await;
    let undone = undone.unwrap();
    assert_eq!(undone.len(), 2);
    for (undone, old) in undone.iter().zip(&old) {
        assert_eq!(undone.item.content, old.content);
        assert_eq!((undone.previous_version, undone.item.version), (2, 3));
        assert_eq!(undone.item.last_actor, app);
    }
}

#[tokio::test]
async fn an_app_changes_many_items_and_undoes_it() {
    let family = Family::new().await;
    let drawer = drawer(&family, &family.owner, Private).await.id;
    let old = add_many(&family, &drawer, 2).await;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let call = |items: Value| json!({ "drawer_id": drawer, "items": items });
    let entry = |index: usize, title: &str, version: i64, changed: bool| {
        let id = &old[index].id;
        json!({
            "id": id, "title": title, "version": version,
            "previous_version": if changed { version - 1 } else { version }, "changed": changed,
            "web_url": format!("http://localhost:8080/drawers/{drawer}/items/{id}"),
        })
    };

    let updates = json!([
        { "item_id": old[0].id, "expected_version": 1, "title": "Emma", "notes": "Gift",
          "fields": { "author": "Austen" }, "due_on": "2099-03-01", "remind_days_before": 7 },
        { "item_id": old[1].id, "expected_version": 1, "title": "Book 1", "clear": ["reminder"] },
    ]);
    let done = client.ok(UPDATE, call(updates)).await;
    let expected = json!([entry(0, "Emma", 2, true), entry(1, "Book 1", 1, false)]);
    assert_eq!(done, json!({ "items": expected }));
    let cleared = json!([{ "item_id": old[0].id, "expected_version": 2, "clear": ["reminder"] }]);
    client.ok(UPDATE, call(cleared)).await;
    let emma = items::read(family.db(), &family.owner, &old[0].id).await;
    let emma = emma.unwrap().content;
    assert_eq!((&*emma.title, emma.remind_days_before), ("Emma", None));
    assert_eq!(emma.due_on.as_deref(), Some("2099-03-01"));

    let request = json!([{ "item_id": old[0].id, "version": 1, "expected_version": 3 }]);
    let undone = client.ok(REVERT, call(request)).await;
    let expected = json!([entry(0, "Book 0", 4, true)]);
    assert_eq!(undone, json!({ "items": expected }));
}

#[tokio::test]
async fn bad_calls_of_an_app_are_refused_with_advice() {
    let family = Family::new().await;
    let drawer = drawer(&family, &family.owner, Private).await.id;
    let old = add_many(&family, &drawer, 2).await;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let before = state(&family).await;
    let refused = async |tool: &str, items: Value, reasons: &[&str]| {
        let arguments = json!({ "drawer_id": drawer, "items": items });
        let message = client.refused(tool, arguments).await;
        for reason in reasons {
            assert!(message.contains(reason), "{tool}: {message}");
        }
    };

    let good = json!({ "item_id": old[0].id, "expected_version": 1, "title": "Emma" });
    let second = |more: Value| {
        let mut entry = json!({ "item_id": old[1].id, "expected_version": 1 });
        let more = more.as_object().unwrap().clone();
        entry.as_object_mut().unwrap().extend(more);
        entry
    };
    let nothing_saved = "Nothing in this call was saved";
    for (bad, reason) in [
        (second(json!({})), "items[1]: There is nothing to change"),
        (
            second(json!({ "clear": ["reminder"], "remind_days_before": 7 })),
            "items[1]: Send either remind_days_before or clear",
        ),
        (
            second(json!({ "title": "x", "expected_version": 9 })),
            "current version is 1",
        ),
        (good.clone(), "items[1]: This item is already in the call"),
    ] {
        refused(UPDATE, json!([good, bad]), &[reason, nothing_saved]).await;
    }
    let missing = json!([{ "item_id": old[0].id, "version": 1, "expected_version": 1 }]);
    let advice = [
        "This revision does not exist",
        "drawer_items_history",
        nothing_saved,
    ];
    refused(REVERT, missing, &advice).await;
    for tool in [UPDATE, REVERT] {
        refused(tool, json!([]), &["between 1 and 50 items"]).await;
    }
    assert_eq!(state(&family).await, before);

    // An app that can only read has neither of them.
    let reader = Client::new(&family.app, &family.owner, "drawers:read").await;
    let names = reader.tool_names().await;
    for tool in [UPDATE, REVERT] {
        assert!(!names.iter().any(|name| name == tool));
        let message = reader.refused(tool, json!({})).await;
        assert!(message.contains("can only read drawers"), "{message}");
    }
}

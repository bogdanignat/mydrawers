use mydrawers::drawers::{
    Error, items,
    model::{
        Actor, DrawerUpdate, ItemFilter, ItemUpdate,
        Visibility::{Private, Shared},
    },
    service,
};
use serde_json::json;

use crate::{
    add, books,
    common::{
        drawers::new_drawer,
        family::{Family, through_mcp},
    },
    drawer, fields, outcome, spec, state, titled,
};

fn named(name: &str) -> DrawerUpdate {
    DrawerUpdate {
        name: Some(name.to_owned()),
        ..DrawerUpdate::default()
    }
}

fn due(day: &str) -> ItemUpdate {
    ItemUpdate {
        due_on: Some(day.to_owned()),
        ..ItemUpdate::default()
    }
}

fn query(query: &str) -> ItemFilter {
    ItemFilter {
        query: query.to_owned(),
        ..ItemFilter::default()
    }
}

/// The titles of the items found, in their order.
async fn found(
    family: &Family,
    actor: &Actor,
    drawer_id: &str,
    filter: &ItemFilter,
) -> Vec<String> {
    let page = items::list(family.db(), actor, drawer_id, filter).await;
    let items = page.unwrap().items.into_iter();
    items.map(|item| item.content.title).collect()
}

#[tokio::test]
async fn a_change_of_a_drawer_raises_its_version() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let created = service::create(db, owner, " Books ", Shared, spec(books())).await;
    let created = created.unwrap();
    assert_eq!((&*created.name, created.version), ("Books", 1));
    assert_eq!((&*created.owner_name, created.visibility), ("Ana", Shared));
    assert_eq!(created.view_spec, spec(books()));
    assert_eq!(created.last_actor, *owner);

    let app = through_mcp(owner);
    let version = service::update(db, &app, &created.id, 1, named("Novels")).await;
    assert_eq!(version.unwrap(), 2);
    let changed = service::read(db, owner, &created.id).await.unwrap();
    assert_eq!((&*changed.name, changed.version), ("Novels", 2));
    assert_eq!(changed.last_actor, app);

    let before = state(&family).await;
    let stale = service::update(db, owner, &created.id, 1, named("Old")).await;
    match stale {
        Err(Error::Conflict {
            current_version, ..
        }) => assert_eq!(current_version, 2),
        other => panic!("{other:?}"),
    }
    let same = service::update(db, owner, &created.id, 2, named("Novels ")).await;
    assert_eq!(same.unwrap(), 2);
    for bad in ["", " ", "two\nlines", &"ș".repeat(61)] {
        let updated = service::update(db, owner, &created.id, 2, named(bad)).await;
        assert_eq!(outcome(updated), "invalid", "{bad:?}");
        let created = service::create(db, owner, bad, Private, spec(books())).await;
        assert_eq!(outcome(created), "invalid", "{bad:?}");
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_change_of_an_item_raises_only_its_version() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let drawer = drawer(&family, owner, Shared).await;
    let item = add(&family, owner, &drawer.id, titled(" Ion ")).await;
    assert_eq!((&*item.content.title, item.version), ("Ion", 1));
    assert_eq!(item.last_actor, *owner);

    let app = through_mcp(&family.member);
    let changed = items::update(db, &app, &item.id, 1, due("2027-03-01")).await;
    let changed = changed.unwrap();
    assert_eq!(changed.content.due_on.as_deref(), Some("2027-03-01"));
    assert_eq!((&*changed.content.title, changed.version), ("Ion", 2));
    assert_eq!(changed.last_actor, app);
    let read = service::read(db, owner, &drawer.id).await.unwrap();
    assert_eq!(read.version, 1);

    let before = state(&family).await;
    let stale = items::update(db, owner, &item.id, 1, titled("Old")).await;
    assert_eq!(outcome(stale), "conflict");
    let same = items::update(db, owner, &item.id, 2, titled("Ion")).await;
    assert_eq!(same.unwrap().version, 2);
    let notes = |notes: String| ItemUpdate {
        notes: Some(notes),
        ..ItemUpdate::default()
    };
    for bad in [
        titled(" "),
        titled("two\nlines"),
        titled(&"ș".repeat(201)),
        notes("ș".repeat(10_001)),
        due("2027-02-29"),
        due("2027-3-1"),
        due("tomorrow"),
    ] {
        let shown = format!("{bad:?}");
        let updated = items::update(db, owner, &item.id, 2, bad).await;
        assert_eq!(outcome(updated), "invalid", "{shown}");
    }
    let untitled = items::create(db, owner, &drawer.id, vec![due("2027-03-01")]).await;
    assert_eq!(outcome(untitled), "invalid");
    assert_eq!(state(&family).await, before);

    let longest = "ș\n".repeat(5000);
    let changed = items::update(db, owner, &item.id, 2, notes(longest.clone())).await;
    let changed = changed.unwrap();
    assert_eq!((changed.content.notes, changed.version), (longest, 3));
    let cleared = items::update(db, owner, &item.id, 3, due("")).await;
    assert_eq!(cleared.unwrap().content.due_on, None);
}

#[tokio::test]
async fn limits_are_enforced() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let mut last = String::new();
    for _ in 0..50 {
        last = drawer(&family, owner, Private).await.id;
    }
    let batch = |size| (0..size).map(|_| titled("Ion")).collect::<Vec<_>>();
    for size in [0, 51] {
        let refused = items::create(db, owner, &last, batch(size)).await;
        assert_eq!(outcome(refused), "invalid", "{size}");
    }
    for _ in 0..20 {
        items::create(db, owner, &last, batch(50)).await.unwrap();
    }

    let before = state(&family).await;
    let refused = service::create(db, owner, "Books", Private, spec(books())).await;
    assert_eq!(outcome(refused), "invalid");
    let refused = items::create(db, owner, &last, batch(1)).await;
    assert_eq!(outcome(refused), "invalid");
    assert_eq!(state(&family).await, before);

    drawer(&family, &family.member, Private).await;
    for (limit, count) in [(None, 30), (Some(0), 1), (Some(1000), 100)] {
        let filter = ItemFilter {
            limit,
            ..ItemFilter::default()
        };
        let page = items::list(db, owner, &last, &filter).await.unwrap();
        assert_eq!((page.items.len(), page.has_more), (count, true));
    }
}

#[tokio::test]
async fn a_drawer_can_show_the_newest_dates_first() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let mut newest_first = books();
    let mut before = newest_first.clone();
    before["fields"][2]["kind"] = json!("text");
    let id = new_drawer(&family, owner, Shared, spec(before)).await.id;
    let bought = [
        ("New", "2026-12-01"),
        ("Not a date", "May 2013"),
        ("Old", "2013-05-06"),
        ("Same day", "2026-12-01"),
    ];
    for (title, bought) in bought {
        let item = ItemUpdate {
            title: Some(title.to_owned()),
            due_on: (title == "Old").then(|| "2027-03-01".to_owned()),
            ..fields(&[("bought", bought)])
        };
        add(&family, owner, &id, item).await;
    }
    add(&family, owner, &id, titled("Undated")).await;
    let changed_first = found(&family, owner, &id, &query("")).await;
    assert_eq!(
        changed_first,
        ["Undated", "Same day", "Old", "Not a date", "New"]
    );

    let by_field = ["Same day", "New", "Old", "Undated", "Not a date"];
    let by_due_on = ["Old", "Undated", "Same day", "Not a date", "New"];
    for (version, key, expected) in [(1, "bought", by_field), (2, "due_on", by_due_on)] {
        newest_first["newest_by"] = json!(key);
        let update = DrawerUpdate {
            view_spec: Some(spec(newest_first.clone())),
            ..DrawerUpdate::default()
        };
        let updated = service::update(db, owner, &id, version, update).await;
        updated.unwrap();
        assert_eq!(
            found(&family, owner, &id, &query("")).await,
            expected,
            "{key}"
        );
    }
}

#[tokio::test]
async fn items_are_found_by_words_and_by_date() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Shared).await.id;
    let ion = ItemUpdate {
        notes: Some("ȘTEFAN's copy, 100%\nhardcover".to_owned()),
        due_on: Some("2027-03-01".to_owned()),
        ..fields(&[("author", "Rebreanu")])
    };
    let ion = ItemUpdate {
        title: Some("Pădurea spânzuraților".to_owned()),
        ..ion
    };
    let ion = add(&family, owner, &id, ion).await;
    add(&family, owner, &id, titled("Emma")).await;
    let other = drawer(&family, owner, Shared).await.id;
    add(&family, owner, &other, titled("Pădurea")).await;

    // The third one has the comma below as a separate character.
    for words in [
        "REBREANU pădurea",
        "0%",
        "s\u{326}tefan hardcover",
        "padurea stefan",
    ] {
        let titles = found(&family, &family.member, &id, &query(words)).await;
        assert_eq!(titles, ["Pădurea spânzuraților"], "{words}");
    }
    for words in ["rebreanu emma", "r%u", "_", "author", "' OR 1=1 --"] {
        let titles = found(&family, owner, &id, &query(words)).await;
        assert!(titles.is_empty(), "{words}");
    }
    // A word of only combining marks is ignored, so the second one is like an empty query.
    for words in ["", "\u{326}"] {
        let all = found(&family, owner, &id, &query(words)).await;
        assert_eq!(all.len(), 2, "{words:?}");
    }
    for (day, count) in [("2027-03-01", 0), ("2027-03-02", 1)] {
        let filter = ItemFilter {
            due_before: Some(day.to_owned()),
            ..ItemFilter::default()
        };
        let titles = found(&family, owner, &id, &filter).await;
        assert_eq!(titles.len(), count, "{day}");
    }
    let bad_day = ItemFilter {
        due_before: Some("2027-3-2".to_owned()),
        ..ItemFilter::default()
    };
    for bad in [bad_day, query(&"a ".repeat(21)), query(&"ș".repeat(201))] {
        let refused = items::list(db, owner, &id, &bad).await;
        assert_eq!(outcome(refused), "invalid", "{bad:?}");
    }

    // The search follows the changes.
    let changed = items::update(db, owner, &ion.id, 1, fields(&[("author", "")])).await;
    changed.unwrap();
    assert!(
        found(&family, owner, &id, &query("rebreanu"))
            .await
            .is_empty()
    );
}

//! What the items had before, and who may see it.

use mydrawers::drawers::{
    items,
    model::{
        Actor, DrawerUpdate, Item, ItemRevision, ItemUpdate,
        Visibility::{Private, Shared},
    },
    revisions, service, trash,
};
use serde_json::json;

use crate::{
    add, books,
    common::{
        drawers::share_with,
        family::{Family, through_mcp},
        mcp::Client,
    },
    drawer, fields, new_drawer, outcome, spec, state, titled,
};

/// Changes the current version of an item.
async fn change(family: &Family, actor: &Actor, id: &str, update: ItemUpdate) -> Item {
    let version = items::read(family.db(), actor, id).await.unwrap().version;
    let changed = items::update(family.db(), actor, id, version, update).await;
    changed.unwrap()
}

/// Changes the current version of a drawer, as its owner.
async fn change_drawer(family: &Family, id: &str, update: DrawerUpdate) {
    let (db, owner) = (family.db(), &family.owner);
    let version = service::read(db, owner, id).await.unwrap().version;
    service::update(db, owner, id, version, update)
        .await
        .unwrap();
}

async fn share_with_all(family: &Family, id: &str) {
    let update = DrawerUpdate {
        visibility: Some(Shared),
        ..DrawerUpdate::default()
    };
    change_drawer(family, id, update).await;
}

/// The versions that `actor` can list, after checking that he can read exactly those.
async fn versions(family: &Family, actor: &Actor, drawer: &str, item: &str) -> Vec<i64> {
    let db = family.db();
    let listed = revisions::list(db, actor, drawer, item).await.unwrap();
    let listed: Vec<_> = listed.iter().map(|revision| revision.version).collect();
    let current = items::read(db, actor, item).await.unwrap().version;
    for version in 0..=current {
        let read = revisions::read(db, actor, drawer, item, version).await;
        let expected = match listed.contains(&version) {
            true => "ok",
            false => "not found",
        };
        assert_eq!(outcome(read), expected, "{} {version}", actor.label);
    }
    listed
}

/// As if all that was done until now was done 10 seconds earlier.
async fn later(family: &Family) {
    for sql in [
        "UPDATE drawers SET history_from = history_from - 10 WHERE history_from > 0",
        "UPDATE drawer_item_revisions SET created_at = created_at - 10",
    ] {
        family.app.execute(sql).await;
    }
}

#[tokio::test]
async fn every_change_keeps_exactly_what_it_replaced() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let app = through_mcp(owner);
    let drawer = drawer(&family, owner, Private).await.id;
    let new = ItemUpdate {
        notes: Some("A gift\n".to_owned()),
        due_on: Some("2027-03-01".to_owned()),
        remind_days_before: Some(Some(7)),
        title: Some("Ion".to_owned()),
        ..fields(&[("author", "Rebreanu"), ("pages", "400")])
    };
    let first = add(&family, owner, &drawer, new).await;
    let id = &first.id;
    assert_eq!(versions(&family, owner, &drawer, id).await, [0; 0]);

    // One right after the other, also by the same actor.
    let second = change(&family, owner, id, titled("Emma")).await;
    let third = change(&family, owner, id, fields(&[("author", "Austen")])).await;
    let without_date = ItemUpdate {
        due_on: Some(String::new()),
        ..ItemUpdate::default()
    };
    let fourth = change(&family, &app, id, without_date).await;
    assert_eq!(fourth.version, 4);

    let listed = revisions::list(db, owner, &drawer, id).await.unwrap();
    let titles = listed.iter().map(|old| (old.version, old.title.as_str()));
    assert_eq!(
        titles.collect::<Vec<_>>(),
        [(3, "Emma"), (2, "Emma"), (1, "Ion")]
    );
    for (old, listed, by) in [
        (&third, &listed[0], &app),
        (&second, &listed[1], owner),
        (&first, &listed[2], owner),
    ] {
        let read = revisions::read(db, owner, &drawer, id, old.version).await;
        let ItemRevision {
            version,
            content,
            replaced_by,
            created_at,
        } = read.unwrap();
        assert_eq!((version, &content), (old.version, &old.content));
        assert!(replaced_by == *by && listed.replaced_by == *by);
        assert_eq!(created_at, listed.created_at);
        assert!(created_at >= first.created_at);
    }

    // What changes nothing or is refused leaves no revision.
    let before = state(&family).await;
    let same = change(&family, owner, id, titled("Emma")).await;
    assert_eq!(same.version, 4);
    let stale = items::update(db, owner, id, 3, titled("Ion")).await;
    assert_eq!(outcome(stale), "conflict");
    let bad = items::update(db, owner, id, 4, fields(&[("status", "Lost")])).await;
    assert_eq!(outcome(bad), "invalid");
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn old_revisions_are_deleted() {
    let family = Family::new().await;
    let owner = &family.owner;
    let drawer = drawer(&family, owner, Private).await.id;
    let mut kept = Vec::new();
    // How many there are, how many of them are older than a week, and the first one that is kept.
    for (count, old, first) in [(10, 10, 1), (120, 120, 92), (120, 0, 22), (60, 20, 21)] {
        let item = add(&family, owner, &drawer, titled("Ion")).await.id;
        let insert = "WITH RECURSIVE numbers (version) AS (
                SELECT 1 UNION ALL SELECT version + 1 FROM numbers WHERE version < ?2)
            INSERT INTO drawer_item_revisions
            SELECT hex(randomblob(8)), ?1, version, 'Old', '', '{}', NULL, NULL, 'user', 'ana', 'Ana',
                unixepoch() - iif(version <= ?3, 8, 6) * 24 * 60 * 60
            FROM numbers";
        let insert = sqlx::query(insert).bind(&item).bind(count).bind(old);
        insert.execute(family.db()).await.unwrap();
        let raise = sqlx::query("UPDATE drawer_items SET version = ? WHERE id = ?");
        let raise = raise.bind(count + 1).bind(&item);
        raise.execute(family.db()).await.unwrap();
        change(&family, owner, &item, titled("Emma")).await;
        let expected: Vec<i64> = (first..=count + 1).rev().collect();
        kept.push((item, expected));
    }
    // Checked at the end, because those of the other items must stay.
    for (item, expected) in kept {
        assert_eq!(versions(&family, owner, &drawer, &item).await, expected);
    }
}

#[tokio::test]
async fn what_was_replaced_before_sharing_stays_with_the_owner() {
    let family = Family::new().await;
    let (owner, member, admin) = (&family.owner, &family.member, &family.admin);
    for with_all in [true, false] {
        let drawer = &drawer(&family, owner, Private).await.id;
        let item = &add(&family, owner, drawer, titled("Secret")).await.id;
        change(&family, owner, item, titled("Private")).await;
        change(&family, owner, item, titled("Ion")).await;
        let seen_by = async |actor| versions(&family, actor, drawer, item).await;

        // In the same second as the changes.
        match with_all {
            true => share_with_all(&family, drawer).await,
            false => drop(share_with(&family, drawer, &[member]).await),
        }
        assert_eq!(seen_by(owner).await, [2, 1]);
        assert_eq!(seen_by(member).await, [0; 0]);

        later(&family).await;
        change(&family, member, item, titled("Emma")).await;
        assert_eq!(seen_by(owner).await, [3, 2, 1]);
        assert_eq!(seen_by(member).await, [3]);

        // Another name or look does not change who sees the drawer.
        let look = DrawerUpdate {
            name: Some("Novels".to_owned()),
            view_spec: Some(spec(json!({ "layout": "list" }))),
            ..DrawerUpdate::default()
        };
        change_drawer(&family, drawer, look).await;
        assert_eq!(seen_by(member).await, [3]);

        // From now on the admin sees it too, or no longer as one of all the members.
        share_with(&family, drawer, &[member, admin]).await;
        assert_eq!(seen_by(owner).await, [3, 2, 1]);
        for actor in [member, admin] {
            assert_eq!(seen_by(actor).await, [0; 0]);
        }
        later(&family).await;
        change(&family, owner, item, titled("Ion")).await;
        for actor in [member, admin] {
            assert_eq!(seen_by(actor).await, [4]);
        }
    }
}

#[tokio::test]
async fn a_change_in_the_second_of_sharing_is_hidden_from_the_others() {
    let family = Family::new().await;
    let (owner, member) = (&family.owner, &family.member);
    let drawer = drawer(&family, owner, Private).await.id;
    let item = add(&family, owner, &drawer, titled("Ion")).await.id;
    change(&family, owner, &item, titled("Emma")).await;
    share_with_all(&family, &drawer).await;
    let same = "UPDATE drawer_item_revisions SET created_at = (SELECT history_from FROM drawers)";
    let next =
        "UPDATE drawer_item_revisions SET created_at = (SELECT history_from + 1 FROM drawers)";
    for (sql, seen) in [(same, &[][..]), (next, &[1])] {
        family.app.execute(sql).await;
        assert_eq!(versions(&family, member, &drawer, &item).await, seen);
        assert_eq!(versions(&family, owner, &drawer, &item).await, [1]);
    }

    // Even if the clock was set back, sharing again hides no less than before.
    let ahead = "UPDATE drawers SET history_from = history_from + 1000";
    family.app.execute(ahead).await;
    let from = "SELECT history_from FROM drawers";
    let before = family.app.number(from).await;
    share_with(&family, &drawer, &[member]).await;
    assert_eq!(family.app.number(from).await, before);
}

#[tokio::test]
async fn what_was_replaced_before_the_clock_was_set_back_stays_with_the_owner() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    for in_trash in [false, true] {
        let drawer = &drawer(&family, owner, Private).await.id;
        let item = &add(&family, owner, drawer, titled("Secret")).await.id;
        change(&family, owner, item, titled("Ion")).await;
        let ahead = "UPDATE drawer_item_revisions SET created_at = unixepoch() + 3600";
        family.app.execute(ahead).await;
        if in_trash {
            let ids = [item.clone()];
            trash::put_items(db, owner, drawer, &ids).await.unwrap();
        }
        share_with_all(&family, drawer).await;
        if in_trash {
            let restored = trash::restore_item(db, owner, drawer, item).await;
            restored.unwrap();
        }
        assert_eq!(versions(&family, member, drawer, item).await, [0; 0]);
        assert_eq!(versions(&family, owner, drawer, item).await, [1]);
    }
}

#[tokio::test]
async fn a_history_that_the_actor_may_not_see_does_not_exist() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let private = drawer(&family, owner, Private).await.id;
    let other = drawer(&family, owner, Shared).await.id;
    let item = add(&family, owner, &private, titled("Ion")).await.id;
    change(&family, owner, &item, titled("Emma")).await;
    let hidden = async |actor: &Actor, drawer: &str| {
        let list = revisions::list(db, actor, drawer, &item).await;
        let read = revisions::read(db, actor, drawer, &item, 1).await;
        assert_eq!((outcome(list), outcome(read)), ("not found", "not found"));
    };
    hidden(member, &private).await;
    hidden(&family.admin, &private).await;
    for actor in [owner, member] {
        hidden(actor, &other).await;
    }

    let ids = [item.clone()];
    trash::put_items(db, owner, &private, &ids).await.unwrap();
    hidden(owner, &private).await;
    let restored = trash::restore_item(db, owner, &private, &item).await;
    restored.unwrap();
    assert_eq!(versions(&family, owner, &private, &item).await, [1]);

    trash::put_drawer(db, owner, &private).await.unwrap();
    hidden(owner, &private).await;
    trash::restore_drawer(db, owner, &private).await.unwrap();
    hidden(member, &private).await;
}

#[tokio::test]
async fn a_drawer_from_the_trash_is_shared_again_without_its_history() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let drawer = drawer(&family, owner, Shared).await.id;
    let item = add(&family, owner, &drawer, titled("Ion")).await.id;
    change(&family, owner, &item, titled("Emma")).await;
    // Nothing was private in a drawer that was shared from the start.
    assert_eq!(versions(&family, member, &drawer, &item).await, [1]);

    trash::put_drawer(db, owner, &drawer).await.unwrap();
    trash::restore_drawer(db, owner, &drawer).await.unwrap();
    change(&family, owner, &item, titled("Secret")).await;
    change(&family, owner, &item, titled("Ion")).await;
    share_with_all(&family, &drawer).await;
    assert_eq!(versions(&family, member, &drawer, &item).await, [0; 0]);
    assert_eq!(versions(&family, owner, &drawer, &item).await, [3, 2, 1]);
}

#[tokio::test]
async fn an_app_reads_the_history_of_an_item() {
    const TOOL: &str = "drawer_items_history";
    let family = Family::new().await;
    let owner = &family.owner;
    let drawer = new_drawer(&family, owner, Private, spec(books())).await.id;
    let new = ItemUpdate {
        title: Some("Ion".to_owned()),
        notes: Some("A gift".to_owned()),
        due_on: Some("2027-03-01".to_owned()),
        remind_days_before: Some(Some(7)),
        ..fields(&[("author", "Rebreanu"), ("pages", "400")])
    };
    let item = add(&family, owner, &drawer, new).await.id;
    change(&family, &through_mcp(owner), &item, titled("Emma")).await;
    // The field `pages` is no longer in the drawer.
    let mut view_spec = books();
    view_spec["fields"].as_array_mut().unwrap().remove(1);
    view_spec["columns"] = json!([]);
    let look = DrawerUpdate {
        view_spec: Some(spec(view_spec)),
        ..DrawerUpdate::default()
    };
    change_drawer(&family, &drawer, look).await;
    family
        .app
        .execute("UPDATE drawer_item_revisions SET created_at = 0")
        .await;

    let client = Client::new(&family.app, owner, "drawers:read").await;
    let all = json!({ "drawer_id": drawer, "item_id": item });
    let of = |version: i64| json!({ "drawer_id": drawer, "item_id": item, "version": version });
    let mut expected = json!({
        "version": 1, "title": "Ion", "replaced_by": "Assistant", "created_at": "1970-01-01T00:00:00Z",
    });
    let listed = client.ok(TOOL, all.clone()).await;
    assert_eq!(listed, json!({ "revisions": [expected] }));
    expected["notes"] = json!("A gift");
    expected["fields"] = json!({ "author": "Rebreanu" });
    expected["due_on"] = json!("2027-03-01");
    expected["remind_days_before"] = json!(7);
    let read = client.ok(TOOL, of(1)).await;
    assert_eq!(read, json!({ "revision": expected }));

    let missing = "This revision does not exist. Use drawer_items_history without a version";
    // The second one is the current one.
    for version in [2, 99, -1] {
        let message = client.refused(TOOL, of(version)).await;
        assert!(message.contains(missing), "{message}");
    }

    let member = Client::new(&family.app, &family.member, "drawers:read").await;
    let message = member.refused(TOOL, all.clone()).await;
    assert!(message.contains("This drawer does not exist"), "{message}");
    share_with_all(&family, &drawer).await;
    assert_eq!(member.ok(TOOL, all).await, json!({ "revisions": [] }));
    let message = member.refused(TOOL, of(1)).await;
    assert!(message.contains(missing), "{message}");
}

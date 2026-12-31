use std::slice::from_ref;

use axum::http::StatusCode;
use mydrawers::{
    drawers::{
        Result,
        files::NewFile,
        items, links,
        model::{
            Actor, LinkedItem,
            Visibility::{Private, Shared},
        },
        trash,
    },
    repo::members,
};
use serde_json::{Value, json};

use crate::{
    add,
    common::{
        drawers::share_with,
        family::{Family, through_mcp},
        mcp::Client,
    },
    drawer,
    files::{Shelf, server},
    outcome, state, titled,
};

/// An item and its drawer.
#[derive(Clone)]
struct Place {
    drawer: String,
    item: String,
}

async fn place(family: &Family, owner: &Actor, drawer: &str, title: &str) -> Place {
    let item = add(family, owner, drawer, titled(title)).await.id;
    let drawer = drawer.to_owned();
    Place { drawer, item }
}

/// Of the owner: a car in a shared drawer and an invoice in a private one.
async fn car_and_invoice(family: &Family) -> (Place, Place) {
    let owner = &family.owner;
    let shared = drawer(family, owner, Shared).await.id;
    let private = drawer(family, owner, Private).await.id;
    let car = place(family, owner, &shared, "Car").await;
    let invoice = place(family, owner, &private, "Service invoice").await;
    (car, invoice)
}

async fn link(family: &Family, actor: &Actor, one: &Place, other: &Place) -> Result<()> {
    let db = family.db();
    links::link(
        db,
        actor,
        &one.drawer,
        &one.item,
        &other.drawer,
        &other.item,
    )
    .await
}

async fn unlink(family: &Family, actor: &Actor, one: &Place, other: &Place) -> Result<bool> {
    let db = family.db();
    links::unlink(
        db,
        actor,
        &one.drawer,
        &one.item,
        &other.drawer,
        &other.item,
    )
    .await
}

async fn listed(family: &Family, actor: &Actor, place: &Place) -> Vec<LinkedItem> {
    let listed = links::list_for_item(family.db(), actor, &place.drawer, &place.item).await;
    listed.unwrap()
}

/// The titles of the items linked to this one, as the actor sees them.
async fn titles(family: &Family, actor: &Actor, place: &Place) -> Vec<String> {
    let listed = listed(family, actor, place).await;
    listed.into_iter().map(|linked| linked.title).collect()
}

#[tokio::test]
async fn a_link_is_on_both_items_and_only_once() {
    let family = Family::new().await;
    let owner = &family.owner;
    let (car, invoice) = car_and_invoice(&family).await;
    let trailer = place(&family, owner, &car.drawer, "Trailer").await;
    for (one, other) in [(&car, &invoice), (&trailer, &car)] {
        let before = state(&family).await;
        assert!(!unlink(&family, owner, one, other).await.unwrap());
        assert_eq!(state(&family).await, before);

        link(&family, &through_mcp(owner), one, other)
            .await
            .unwrap();
        let after = state(&family).await;
        assert_ne!(after, before);
        for (from, to) in [(one, other), (other, one)] {
            let linked = listed(&family, owner, from).await;
            let [linked] = &linked[..] else {
                panic!("{linked:?}");
            };
            assert_eq!((&linked.drawer_id, &linked.item_id), (&to.drawer, &to.item));
            assert_eq!(linked.drawer_name, "Books");
            // Again, by somebody else and in any order.
            link(&family, owner, from, to).await.unwrap();
            assert_eq!(state(&family).await, after);
        }

        // Also in the other order.
        assert!(unlink(&family, owner, other, one).await.unwrap());
        assert!(!unlink(&family, owner, one, other).await.unwrap());
        // Not even the versions of the items have changed.
        assert_eq!(state(&family).await, before);
    }
}

#[tokio::test]
async fn an_item_shows_its_oldest_link_first() {
    let family = Family::new().await;
    let owner = &family.owner;
    let (car, invoice) = car_and_invoice(&family).await;
    let trailer = place(&family, owner, &car.drawer, "Trailer").await;
    let old = "UPDATE drawer_item_links SET created_at = 1";
    link(&family, owner, &car, &trailer).await.unwrap();
    family.app.execute(old).await;
    link(&family, owner, &car, &invoice).await.unwrap();
    let expected = ["Trailer", "Service invoice"];
    assert_eq!(titles(&family, owner, &car).await, expected);
    // Of the same second, by id.
    family.app.execute(old).await;
    let mut linked = listed(&family, owner, &car).await;
    let found: Vec<_> = linked.iter().map(|one| one.item_id.clone()).collect();
    linked.sort_by(|one, other| one.item_id.cmp(&other.item_id));
    let sorted: Vec<_> = linked.into_iter().map(|one| one.item_id).collect();
    assert_eq!(found, sorted);
}

#[tokio::test]
async fn an_item_is_not_linked_to_itself() {
    let family = Family::new().await;
    let (car, invoice) = car_and_invoice(&family).await;
    let before = state(&family).await;
    let refused = link(&family, &family.owner, &car, &car).await.unwrap_err();
    let message = "An item cannot be linked to itself.";
    assert_eq!(refused.to_string(), message);
    let removed = unlink(&family, &family.owner, &car, &car).await;
    assert!(!removed.unwrap());
    // Nor does this say that a hidden item exists.
    let refused = link(&family, &family.member, &invoice, &invoice).await;
    assert_eq!(outcome(refused), "not found");
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn an_item_has_at_most_50_links() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let (car, invoice) = car_and_invoice(&family).await;
    // Their ids are before and after the one of the item that is full.
    let older = place(&family, owner, &car.drawer, "Older").await;
    let full = place(&family, owner, &car.drawer, "Full").await;
    let newer = place(&family, owner, &car.drawer, "Newer").await;
    let batch = (0..49).map(|_| titled("Receipt")).collect();
    let receipts = items::create(db, owner, &invoice.drawer, batch).await;
    for receipt in receipts.unwrap() {
        let receipt = Place {
            drawer: receipt.drawer_id,
            item: receipt.id,
        };
        link(&family, owner, &full, &receipt).await.unwrap();
    }
    link(&family, owner, &full, &car).await.unwrap();
    assert_eq!(listed(&family, owner, &full).await.len(), 50);

    let before = state(&family).await;
    for new in [&older, &newer] {
        // The member sees only one of the 50 links, but all of them count.
        for actor in [owner, member] {
            for (one, other) in [(new, &full), (&full, new)] {
                let refused = link(&family, actor, one, other).await.unwrap_err();
                let message = "An item can have at most 50 links.";
                assert_eq!(refused.to_string(), message);
            }
        }
    }
    // One that is already there is not one too many.
    link(&family, member, &car, &full).await.unwrap();
    assert_eq!(state(&family).await, before);
    assert_eq!(titles(&family, member, &full).await, ["Car"]);

    assert!(unlink(&family, member, &car, &full).await.unwrap());
    link(&family, member, &newer, &full).await.unwrap();
}

#[tokio::test]
async fn a_link_to_a_hidden_item_does_not_exist_for_others() {
    let family = Family::new().await;
    let owner = &family.owner;
    let (car, invoice) = car_and_invoice(&family).await;
    link(&family, owner, &car, &invoice).await.unwrap();
    assert_eq!(titles(&family, owner, &car).await, ["Service invoice"]);
    assert_eq!(titles(&family, owner, &invoice).await, ["Car"]);

    let arguments = json!({ "drawer_id": car.drawer, "item_id": car.item });
    let (member, admin) = (&family.member, &family.admin);
    for actor in [member, admin] {
        assert_eq!(listed(&family, actor, &car).await, []);
        let hidden = links::list_for_item(family.db(), actor, &invoice.drawer, &invoice.item).await;
        assert_eq!(outcome(hidden), "not found");
        let client = Client::new(&family.app, actor, "drawers:read").await;
        let read = client.ok("drawer_items_read", arguments.clone()).await;
        assert_eq!(read["links"], json!([]));
        let read = read.to_string();
        for secret in [&*invoice.drawer, &*invoice.item, "invoice"] {
            assert!(!read.contains(secret), "{read}");
        }
    }

    // Whom the owner has chosen sees it, only as long as he is chosen.
    share_with(&family, &invoice.drawer, &[member]).await;
    assert_eq!(titles(&family, member, &car).await, ["Service invoice"]);
    assert_eq!(listed(&family, admin, &car).await, []);
    share_with(&family, &invoice.drawer, &[]).await;
    assert_eq!(listed(&family, member, &car).await, []);
}

#[tokio::test]
async fn who_does_not_see_both_items_neither_links_nor_unlinks_them() {
    let family = Family::new().await;
    let owner = &family.owner;
    let (car, invoice) = car_and_invoice(&family).await;
    let other = place(&family, owner, &invoice.drawer, "Other invoice").await;
    link(&family, owner, &car, &invoice).await.unwrap();
    let missing = Place {
        drawer: invoice.drawer.clone(),
        item: "missing".to_owned(),
    };
    // The right item, but not in its drawer.
    let misplaced = Place {
        drawer: car.drawer.clone(),
        item: invoice.item.clone(),
    };
    let before = state(&family).await;
    // The same for each of them, so that it does not say which one exists or is linked.
    for hidden in [&invoice, &other, &missing, &misplaced] {
        for (one, other) in [(&car, hidden), (hidden, &car)] {
            for actor in [&family.member, &family.admin] {
                let linked = link(&family, actor, one, other).await.unwrap_err();
                let unlinked = unlink(&family, actor, one, other).await.unwrap_err();
                for refused in [linked, unlinked] {
                    assert_eq!(refused.to_string(), "This item does not exist.");
                }
            }
        }
    }
    for wrong in [&missing, &misplaced] {
        let refused = link(&family, owner, &car, wrong).await;
        assert_eq!(outcome(refused), "not found");
        let refused = unlink(&family, owner, &car, wrong).await;
        assert_eq!(outcome(refused), "not found");
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_disabled_user_does_not_change_links() {
    let family = Family::new().await;
    let (db, member) = (family.db(), &family.member);
    let shared = drawer(&family, member, Shared).await.id;
    let car = place(&family, member, &shared, "Car").await;
    let invoice = place(&family, member, &shared, "Service invoice").await;
    let trailer = place(&family, member, &shared, "Trailer").await;
    link(&family, member, &car, &invoice).await.unwrap();
    assert!(members::disable(db, &member.user.id).await.unwrap());

    let before = state(&family).await;
    let refused = link(&family, member, &car, &trailer).await;
    assert_eq!(outcome(refused), "forbidden");
    let refused = unlink(&family, member, &car, &invoice).await;
    assert_eq!(outcome(refused), "forbidden");
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_link_is_hidden_while_an_item_or_its_drawer_is_in_the_trash() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let (car, invoice) = car_and_invoice(&family).await;
    link(&family, owner, &car, &invoice).await.unwrap();
    let is_hidden = async || {
        assert_eq!(listed(&family, owner, &car).await, []);
        let before = state(&family).await;
        let refused = link(&family, owner, &car, &invoice).await;
        assert_eq!(outcome(refused), "not found");
        let refused = unlink(&family, owner, &car, &invoice).await;
        assert_eq!(outcome(refused), "not found");
        assert_eq!(state(&family).await, before);
    };

    trash::put_items(db, owner, &invoice.drawer, from_ref(&invoice.item))
        .await
        .unwrap();
    is_hidden().await;
    trash::restore_item(db, owner, &invoice.drawer, &invoice.item)
        .await
        .unwrap();
    assert_eq!(titles(&family, owner, &car).await, ["Service invoice"]);

    trash::put_drawer(db, owner, &invoice.drawer).await.unwrap();
    is_hidden().await;
    trash::restore_drawer(db, owner, &invoice.drawer)
        .await
        .unwrap();
    assert_eq!(titles(&family, owner, &car).await, ["Service invoice"]);

    // Deleted for good, together with its link.
    trash::put_drawer(db, owner, &invoice.drawer).await.unwrap();
    trash::purge_drawer(db, owner, &invoice.drawer)
        .await
        .unwrap();
    let left = family.app.number("SELECT COUNT(*) FROM drawer_item_links");
    assert_eq!(left.await, 0);
}

#[tokio::test]
async fn a_failed_upload_keeps_a_new_item_that_is_already_linked() {
    // The new item is once the first and once the second one of the pair.
    for older_id in ["0", "z"] {
        let shelf = Shelf::new().await;
        let older = "INSERT INTO drawer_items (id, drawer_id, title, search_key, version,
                last_actor_type, last_actor_id, last_actor_label, created_at, updated_at)
            SELECT ?, id, 'Reviews', 'reviews', 1, 'user', owner_id, 'Ana', 0, 0 FROM drawers";
        let query = sqlx::query(older).bind(older_id);
        query.execute(shelf.family.db()).await.unwrap();
        let sql = "INSERT INTO drawer_item_links
                (item_a, item_b, actor_type, actor_id, actor_label, created_at)
            SELECT min(new.id, older.id), max(new.id, older.id), 'user', drawers.owner_id, 'Ana', 1
            FROM drawer_items AS new JOIN drawers ON drawers.id = new.drawer_id
            JOIN drawer_items AS older ON older.title = 'Reviews'
            WHERE new.title = 'Emma'";
        let (broken, _) = server(&shelf.family, sql, StatusCode::INTERNAL_SERVER_ERROR).await;
        let batch = vec![NewFile::new("Emma.epub", "content".into())];
        assert_eq!(shelf.upload_batch(&broken, batch).await, "unavailable");
        let kept = "SELECT COUNT(*) FROM drawer_items WHERE title = 'Emma'";
        assert_eq!(shelf.family.app.number(kept).await, 1, "{older_id}");
    }
}

#[tokio::test]
async fn items_are_linked_read_and_unlinked_through_the_tools() {
    let family = Family::new().await;
    let (car, invoice) = car_and_invoice(&family).await;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let pair = json!({
        "drawer_id": car.drawer, "item_id": car.item,
        "other_drawer_id": invoice.drawer, "other_item_id": invoice.item,
    });
    let read = async |client: &Client<'_>, place: &Place| -> Value {
        let item = json!({ "drawer_id": place.drawer, "item_id": place.item });
        client.ok("drawer_items_read", item).await["links"].clone()
    };
    for _ in 0..2 {
        let linked = client.ok("drawer_items_link", pair.clone()).await;
        assert_eq!(linked, json!({ "linked": true }));
    }
    let shown = |place: &Place, title: &str| {
        let Place { drawer, item } = place;
        json!([{
            "drawer_id": drawer, "drawer_name": "Books", "item_id": item, "title": title,
            "web_url": format!("http://localhost:8080/drawers/{drawer}/items/{item}"),
        }])
    };
    let on_car = shown(&invoice, "Service invoice");
    assert_eq!(read(&client, &car).await, on_car);
    assert_eq!(read(&client, &invoice).await, shown(&car, "Car"));

    // Who may only read sees the links, but does not change them.
    let reader = Client::new(&family.app, &family.owner, "drawers:read").await;
    let member = Client::new(&family.app, &family.member, "drawers:write").await;
    assert_eq!(read(&reader, &car).await, on_car);
    let before = state(&family).await;
    for tool in ["drawer_items_link", "drawer_items_unlink"] {
        let refused = reader.refused(tool, pair.clone()).await;
        assert!(refused.contains("can only read drawers"), "{refused}");
        let refused = member.refused(tool, pair.clone()).await;
        assert!(refused.contains("This item does not exist"), "{refused}");
    }
    assert_eq!(state(&family).await, before);

    for removed in [true, false] {
        let unlinked = client.ok("drawer_items_unlink", pair.clone()).await;
        assert_eq!(unlinked, json!({ "removed": removed }));
    }
    assert_eq!(read(&client, &car).await, json!([]));
}

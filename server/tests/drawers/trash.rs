use std::slice::from_ref;

use mydrawers::drawers::{
    items,
    model::{
        ItemFilter, RecordedActor,
        Visibility::{Private, Shared},
    },
    service, trash,
};

use crate::{
    add,
    common::{
        drawers::share_with,
        family::{Family, through_mcp},
    },
    drawer, outcome, state, titled,
};

/// The version of a drawer or an item and who changed it last, also while it is in the trash.
async fn last_change(family: &Family, id: &str) -> (i64, RecordedActor) {
    let sql = "SELECT version, last_actor_type, last_actor_id, last_actor_label
         FROM drawers WHERE id = ?1
         UNION ALL
         SELECT version, last_actor_type, last_actor_id, last_actor_label
         FROM drawer_items WHERE id = ?1";
    let query = sqlx::query_as(sql).bind(id);
    let (version, kind, user_id, label) = query.fetch_one(family.db()).await.unwrap();
    let actor = RecordedActor {
        kind,
        user_id,
        label,
    };
    (version, actor)
}

#[tokio::test]
async fn a_restored_drawer_is_private_and_has_the_same_items() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    for is_shared_with_all in [true, false] {
        let id = drawer(&family, owner, Shared).await.id;
        let kept = add(&family, owner, &id, titled("Ion")).await;
        let trashed = add(&family, owner, &id, titled("Emma")).await.id;
        trash::put_items(db, member, &id, from_ref(&trashed))
            .await
            .unwrap();
        if !is_shared_with_all {
            share_with(&family, &id, &[member]).await;
        }
        let old = service::read(db, member, &id).await.unwrap();
        assert_eq!(old.item_count, 1);

        let app = through_mcp(owner);
        let mover = match is_shared_with_all {
            true => &family.admin,
            false => &app,
        };
        trash::put_drawer(db, mover, &id).await.unwrap();
        let (version, actor) = last_change(&family, &id).await;
        assert_eq!(version, old.version + 1);
        assert_eq!(actor, *mover);
        let gone = service::read(db, owner, &id).await;
        assert_eq!(outcome(gone), "not found");
        trash::restore_drawer(db, owner, &id).await.unwrap();

        let restored = service::read(db, owner, &id).await.unwrap();
        assert_eq!(restored.visibility, Private);
        assert!(restored.members.0.is_empty());
        assert_eq!(
            (restored.version, restored.item_count),
            (old.version + 2, 1)
        );
        assert_eq!(restored.last_actor, *owner);
        let hidden = service::read(db, member, &id).await;
        assert_eq!(outcome(hidden), "not found");
        let same = items::read(db, owner, &kept.id).await.unwrap();
        assert_eq!(same.version, kept.version);
        let left = trash::list(db, owner, None, None).await.unwrap();
        assert!(left.drawers.is_empty());
        assert!(left.items.iter().any(|item| item.id == trashed));
    }
}

#[tokio::test]
async fn an_item_in_the_trash_is_not_found_or_counted() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Shared).await.id;
    let ion = add(&family, owner, &id, titled("Ion")).await.id;
    add(&family, owner, &id, titled("Emma")).await;
    let app = through_mcp(&family.member);
    trash::put_items(db, &app, &id, from_ref(&ion))
        .await
        .unwrap();
    let (version, actor) = last_change(&family, &ion).await;
    assert_eq!(version, 2);
    assert_eq!(actor, app);

    for (query, count) in [("", 1), ("ion", 0)] {
        let filter = ItemFilter {
            query: query.to_owned(),
            ..ItemFilter::default()
        };
        let page = items::list(db, owner, &id, &filter).await.unwrap();
        assert_eq!(page.items.len(), count, "{query:?}");
    }
    assert_eq!(items::counts(db, owner).await.unwrap()[&id], 1);
    let read = service::read(db, owner, &id).await.unwrap();
    assert_eq!((read.item_count, read.version), (1, 1));

    trash::restore_item(db, owner, &id, &ion).await.unwrap();
    let restored = items::read(db, &family.member, &ion).await.unwrap();
    assert_eq!(restored.version, 3);
    assert_eq!(restored.last_actor, *owner);
    assert_eq!(items::counts(db, owner).await.unwrap()[&id], 2);
}

#[tokio::test]
async fn many_items_are_moved_at_once_and_restored_one_by_one() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Private).await.id;
    let batch = ["Ion", "Emma", "Ana", "Kept"].map(titled).into();
    let created = items::create(db, owner, &id, batch).await.unwrap();
    let ids: Vec<_> = created.into_iter().map(|item| item.id).collect();
    let [ion, emma, ana, kept] = &ids[..] else {
        panic!("not four items");
    };
    let active = async || {
        let page = items::list(db, owner, &id, &ItemFilter::default()).await;
        let mut ids: Vec<_> = page.unwrap().items.into_iter().map(|one| one.id).collect();
        ids.sort();
        ids
    };

    // One of them twice.
    let sent = [ion, emma, ion, ana].map(String::clone);
    let moved = trash::put_items(db, owner, &id, &sent).await;
    assert_eq!(moved.unwrap(), 3);
    assert_eq!(active().await, from_ref(kept));
    let listed = trash::list(db, owner, None, None).await.unwrap();
    assert_eq!(listed.items.len(), 3);
    for item in [ion, emma, ana] {
        assert!(listed.items.iter().any(|one| one.id == *item));
        assert_eq!(last_change(&family, item).await.0, 2);
        trash::restore_item(db, owner, &id, item).await.unwrap();
    }
    let mut all = ids.clone();
    all.sort();
    assert_eq!(active().await, all);
}

#[tokio::test]
async fn one_wrong_item_keeps_all_out_of_the_trash() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let id = drawer(&family, owner, Shared).await.id;
    let first = add(&family, owner, &id, titled("Ion")).await.id;
    let last = add(&family, owner, &id, titled("Emma")).await.id;
    let gone = add(&family, owner, &id, titled("Gone")).await.id;
    trash::put_items(db, owner, &id, from_ref(&gone))
        .await
        .unwrap();
    let other = drawer(&family, member, Private).await.id;
    let elsewhere = add(&family, member, &other, titled("Ion")).await.id;
    let private = drawer(&family, owner, Private).await.id;
    let hidden = add(&family, owner, &private, titled("Ion")).await.id;

    let before = state(&family).await;
    for wrong in [gone, elsewhere, hidden, "missing".to_owned()] {
        let sent = [first.clone(), wrong, last.clone()];
        let refused = trash::put_items(db, member, &id, &sent).await.unwrap_err();
        // The same for each of them, so that it does not say why.
        assert_eq!(
            refused.to_string(),
            "item_ids[1]: This item does not exist."
        );
        assert_eq!(state(&family).await, before);
    }
    for size in [0, 101] {
        let sent = vec![first.clone(); size];
        let refused = trash::put_items(db, member, &id, &sent).await.unwrap_err();
        assert_eq!(refused.to_string(), "Send between 1 and 100 items at once.");
        assert_eq!(state(&family).await, before);
    }
    let sent = vec![first; 100];
    let moved = trash::put_items(db, member, &id, &sent).await;
    assert_eq!(moved.unwrap(), 1);
}

#[tokio::test]
async fn only_what_is_in_the_trash_is_restored_or_deleted() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Private).await.id;
    let item = add(&family, owner, &id, titled("Ion")).await.id;
    let other = drawer(&family, owner, Private).await.id;
    let item_is_refused = async |drawer: &str, expected: &str| {
        let before = state(&family).await;
        for refused in [
            trash::restore_item(db, owner, drawer, &item).await,
            trash::purge_item(db, owner, drawer, &item).await,
        ] {
            assert_eq!(outcome(refused), expected);
        }
        assert_eq!(state(&family).await, before);
    };

    item_is_refused(&id, "invalid").await;
    let before = state(&family).await;
    for refused in [
        trash::restore_drawer(db, owner, &id).await,
        trash::purge_drawer(db, owner, &id).await,
    ] {
        assert_eq!(outcome(refused), "invalid");
    }
    assert_eq!(state(&family).await, before);

    trash::put_items(db, owner, &id, from_ref(&item))
        .await
        .unwrap();
    item_is_refused(&other, "not found").await;
    // Not one by one while the whole drawer is there.
    trash::put_drawer(db, owner, &id).await.unwrap();
    item_is_refused(&id, "invalid").await;
    let listed = trash::list(db, owner, None, None).await.unwrap();
    assert_eq!((listed.drawers.len(), listed.items.len()), (1, 0));

    trash::purge_drawer(db, owner, &id).await.unwrap();
    let items = family.app.number("SELECT COUNT(*) FROM drawer_items");
    assert_eq!(items.await, 0);
    assert!(service::read(db, owner, &other).await.is_ok());
}

#[tokio::test]
async fn every_item_in_the_trash_is_on_one_page() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Private).await.id;
    let gone = drawer(&family, owner, Private).await.id;
    trash::put_drawer(db, owner, &gone).await.unwrap();
    let batch = ["Ion", "Emma", "Ion", "Emma", "Ion"].map(titled).into();
    items::create(db, owner, &id, batch).await.unwrap();
    // Three at the same time, more than a page has, then two at another time.
    let trash_items = "UPDATE drawer_items SET trashed_at = 1 + (title = 'Ion')";
    family.app.execute(trash_items).await;
    let newest_first = "SELECT id FROM drawer_items ORDER BY trashed_at DESC, id DESC";
    let expected = sqlx::query_scalar::<_, String>(newest_first);
    let expected = expected.fetch_all(db).await.unwrap();

    let (mut found, mut drawers) = (Vec::new(), Vec::new());
    let mut cursor = None;
    loop {
        let page = trash::list(db, owner, cursor.as_ref(), Some(2)).await;
        let page = page.unwrap();
        found.extend(page.items.into_iter().map(|item| item.id));
        drawers.push(page.drawers.len());
        cursor = page.next.map(|next| next.to_string().parse().unwrap());
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(found, expected);
    // The drawers are only on the first page.
    assert_eq!(drawers, [1, 0, 0]);
}

#[tokio::test]
async fn what_is_in_the_trash_still_counts_for_the_limits() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Private).await.id;
    let mut last = drawer(&family, owner, Private).await;
    for _ in 2..50 {
        last = drawer(&family, owner, Private).await;
    }
    for _ in 0..20 {
        let batch = (0..50).map(|_| titled("Ion")).collect();
        items::create(db, owner, &id, batch).await.unwrap();
    }
    let trash_items = "UPDATE drawer_items SET trashed_at = 1";
    family.app.execute(trash_items).await;
    trash::put_drawer(db, owner, &last.id).await.unwrap();

    let new_drawer = async || {
        let view_spec = last.view_spec.clone();
        service::create(db, owner, "Books", Private, view_spec).await
    };
    let new_item = async || items::create(db, owner, &id, vec![titled("Emma")]).await;
    for refused in [
        new_drawer().await.unwrap_err(),
        new_item().await.unwrap_err(),
    ] {
        let message = refused.to_string();
        assert!(message.contains("with those in the trash"), "{message}");
    }
    for (limit, count) in [(None, 30), (Some(0), 1), (Some(1000), 100)] {
        let listed = trash::list(db, owner, None, limit).await.unwrap();
        assert_eq!(listed.items.len(), count);
        assert!(listed.next.is_some());
    }

    let listed = trash::list(db, owner, None, None).await.unwrap();
    let item = &listed.items[0].id;
    trash::purge_item(db, owner, &id, item).await.unwrap();
    new_item().await.unwrap();
    trash::purge_drawer(db, owner, &last.id).await.unwrap();
    new_drawer().await.unwrap();
}

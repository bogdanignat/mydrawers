use mydrawers::{
    db,
    drawers::{
        model::{
            Actor, ItemUpdate,
            Visibility::{Private, Shared},
        },
        search::search,
        trash,
    },
};

use crate::{
    add,
    common::{drawers::share_with, family::Family},
    drawer, fields, outcome, state, titled,
};

async fn found(family: &Family, actor: &Actor, query: &str) -> Vec<String> {
    let hits = search(family.db(), actor, query, 100).await.unwrap();
    hits.into_iter().map(|hit| hit.title).collect()
}

fn forest() -> ItemUpdate {
    ItemUpdate {
        title: Some("Pădurea spânzuraților".to_owned()),
        notes: Some("Ediția lui ȘTEFAN".to_owned()),
        ..fields(&[("author", "Brâncuși")])
    }
}

#[tokio::test]
async fn items_are_found_with_and_without_diacritics() {
    let family = Family::new().await;
    let owner = &family.owner;
    let books = drawer(&family, owner, Shared).await;
    let item = add(&family, owner, &books.id, forest()).await;
    add(&family, owner, &books.id, titled("Emma")).await;

    for query in [
        "padurea",
        "PĂDUREA spanzuratilor",
        "stefan brancusi",
        "ştefan",
        "s\u{326}tefan editia",
    ] {
        let hits = search(family.db(), owner, query, 100).await.unwrap();
        assert_eq!(hits.len(), 1, "{query}");
        assert_eq!(hits[0].id, item.id);
        assert_eq!(hits[0].drawer_id, books.id);
        assert_eq!(hits[0].drawer_name, books.name);
        assert_eq!(hits[0].title, "Pădurea spânzuraților");
        assert_eq!(hits[0].updated_at, item.updated_at);
    }
    for query in ["padurea emma", "p%a", "_", "' OR 1=1 --"] {
        assert!(found(&family, owner, query).await.is_empty(), "{query}");
    }
}

#[tokio::test]
async fn keys_from_before_are_normalized_when_the_database_is_opened() {
    let family = Family::new().await;
    let owner = &family.owner;
    let books = drawer(&family, owner, Shared).await;
    add(&family, owner, &books.id, forest()).await;
    // Not ASCII also after it is normalized.
    add(
        &family,
        owner,
        &books.id,
        titled("Război și pace — Толстой"),
    )
    .await;
    let expected = state(&family).await;

    let old_keys = "UPDATE drawer_items SET search_key = CASE
        WHEN title LIKE 'P%' THEN 'pădurea spânzuraților ediția lui ștefan brâncuși'
        ELSE 'război și pace — толстой ' END";
    family.app.execute(old_keys).await;
    assert!(found(&family, owner, "padurea").await.is_empty());

    // The second time there is nothing left to change.
    for _ in 0..2 {
        let path = family.db().connect_options().get_filename().to_owned();
        db::open(&path).await.unwrap().close().await;
        // Everything else also stays as it was, with the versions and the times.
        assert_eq!(state(&family).await, expected);
    }
    assert_eq!(found(&family, owner, "padurea stefan").await.len(), 1);
    assert_eq!(found(&family, owner, "razboi Толстой").await.len(), 1);
}

#[tokio::test]
async fn a_search_without_words_finds_nothing_and_a_long_one_is_refused() {
    let family = Family::new().await;
    let owner = &family.owner;
    let books = drawer(&family, owner, Shared).await;
    add(&family, owner, &books.id, titled("a")).await;

    // The last one is a mark without a letter.
    for query in ["", " \n\t", "\u{326}"] {
        assert!(found(&family, owner, query).await.is_empty(), "{query:?}");
    }
    for query in ["a ".repeat(20), "ș".repeat(200)] {
        let allowed = search(family.db(), owner, &query, 10).await;
        assert_eq!(outcome(allowed), "ok", "{query}");
    }
    for query in ["a ".repeat(21), "ș".repeat(201)] {
        let refused = search(family.db(), owner, &query, 10).await;
        assert_eq!(outcome(refused), "invalid", "{query}");
    }
}

#[tokio::test]
async fn the_last_changed_come_first_up_to_the_limit() {
    let family = Family::new().await;
    let owner = &family.owner;
    let books = drawer(&family, owner, Shared).await;
    for title in ["Ion 1", "Ion 2", "Ion 3"] {
        add(&family, owner, &books.id, titled(title)).await;
    }
    let times = "UPDATE drawer_items SET updated_at = CASE title WHEN 'Ion 1' THEN 2 ELSE 1 END";
    family.app.execute(times).await;

    assert_eq!(
        found(&family, owner, "ion").await,
        ["Ion 1", "Ion 3", "Ion 2"]
    );
    for (limit, count) in [(0, 1), (2, 2), (u32::MAX, 3)] {
        let hits = search(family.db(), owner, "ion", limit).await.unwrap();
        assert_eq!(hits.len(), count, "{limit}");
    }
}

#[tokio::test]
async fn only_what_the_actor_sees_is_found() {
    let family = Family::new().await;
    let (db, owner, member, admin) = (family.db(), &family.owner, &family.member, &family.admin);
    let private = drawer(&family, owner, Private).await.id;
    let shared = drawer(&family, owner, Shared).await.id;
    let chosen = drawer(&family, owner, Private).await.id;
    let of_member = drawer(&family, member, Private).await.id;
    share_with(&family, &chosen, &[member]).await;
    for (actor, drawer, title) in [
        (owner, &private, "Ion private"),
        (owner, &shared, "Ion shared"),
        (owner, &chosen, "Ion chosen"),
        (member, &of_member, "Ion of the member"),
    ] {
        add(&family, actor, drawer, titled(title)).await;
    }
    let sorted = async |actor| {
        let mut titles = found(&family, actor, "ion").await;
        titles.sort();
        titles
    };
    let of_owner = ["Ion chosen", "Ion private", "Ion shared"];
    assert_eq!(sorted(owner).await, of_owner);
    let seen_by_member = ["Ion chosen", "Ion of the member", "Ion shared"];
    assert_eq!(sorted(member).await, seen_by_member);
    assert_eq!(sorted(admin).await, ["Ion shared"]);

    // An item in the trash, then a whole drawer.
    let trashed = add(&family, owner, &shared, titled("Ion trashed")).await.id;
    trash::put_items(db, owner, &shared, &[trashed])
        .await
        .unwrap();
    assert_eq!(sorted(owner).await, of_owner);
    trash::put_drawer(db, owner, &chosen).await.unwrap();
    assert_eq!(sorted(owner).await, ["Ion private", "Ion shared"]);
    assert_eq!(sorted(member).await, ["Ion of the member", "Ion shared"]);
}

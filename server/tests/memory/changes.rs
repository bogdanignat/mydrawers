use mydrawers::memory::{
    Error,
    model::{
        Actor, Memory, MemoryUpdate,
        Visibility::{self, Private, Shared},
    },
    service,
};

use crate::{
    common::family::{Family, through_mcp},
    outcome, state,
};

async fn save(family: &Family, actor: &Actor, text: &str, visibility: Visibility) -> Memory {
    let saved = service::save(family.db(), actor, None, text, visibility).await;
    saved.unwrap()
}

fn text(text: &str) -> MemoryUpdate {
    MemoryUpdate {
        text: Some(text.to_owned()),
        ..MemoryUpdate::default()
    }
}

fn topic(topic: &str) -> MemoryUpdate {
    MemoryUpdate {
        topic: Some(topic.to_owned()),
        ..MemoryUpdate::default()
    }
}

/// The texts that the actor finds, in their order.
async fn found(family: &Family, actor: &Actor, query: &str) -> Vec<String> {
    let page = service::list(family.db(), actor, query, None, None).await;
    let memories = page.unwrap().memories.into_iter();
    memories.map(|memory| memory.text).collect()
}

#[tokio::test]
async fn a_change_records_who_made_it_and_raises_the_version() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let saved = service::save(db, owner, Some(" Food "), " No nuts ", Shared).await;
    let saved = saved.unwrap();
    assert_eq!((&*saved.topic, &*saved.text), ("Food", "No nuts"));
    assert_eq!((saved.version, &*saved.owner_name), (1, "Ana"));
    assert_eq!(
        (&saved.owner_id, saved.visibility),
        (&owner.user.id, Shared)
    );
    assert_eq!(saved.last_actor, *owner);

    let app = through_mcp(&family.member);
    let version = service::update(db, &app, &saved.id, 1, text("No peanuts")).await;
    assert_eq!(version.unwrap(), 2);
    let page = service::list(db, owner, "", None, None).await.unwrap();
    let changed = &page.memories[0];
    assert_eq!((&*changed.topic, &*changed.text), ("Food", "No peanuts"));
    assert_eq!((changed.version, &*changed.owner_name), (2, "Ana"));
    assert_eq!(changed.last_actor, app);

    let before = state(&family).await;
    let stale = service::update(db, owner, &saved.id, 1, text("Old")).await;
    let current = match stale {
        Err(Error::Conflict { current_version }) => current_version,
        other => panic!("{other:?}"),
    };
    assert_eq!(current, 2);
    let same = service::update(db, owner, &saved.id, 2, text("No peanuts ")).await;
    assert_eq!(same.unwrap(), 2);
    assert_eq!(state(&family).await, before);

    let cleared = service::update(db, owner, &saved.id, 2, topic(" ")).await;
    assert_eq!(cleared.unwrap(), 3);
    assert!(found(&family, owner, "food").await.is_empty());
}

#[tokio::test]
async fn invalid_texts_and_topics_are_refused() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = save(&family, owner, "Fact", Private).await.id;
    let before = state(&family).await;
    for bad in ["", " \n\t", &"ș".repeat(301), "two\nlines", "a\u{7}bell"] {
        let saved = service::save(db, owner, None, bad, Private).await;
        assert_eq!(outcome(saved), "invalid", "{bad:?}");
        let updated = service::update(db, owner, &id, 1, text(bad)).await;
        assert_eq!(outcome(updated), "invalid", "{bad:?}");
    }
    for bad in [&*"ș".repeat(41), "two\nlines", "a\u{7}bell"] {
        let saved = service::save(db, owner, Some(bad), "Fact", Private).await;
        assert_eq!(outcome(saved), "invalid", "{bad:?}");
        let updated = service::update(db, owner, &id, 1, topic(bad)).await;
        assert_eq!(outcome(updated), "invalid", "{bad:?}");
    }
    assert_eq!(state(&family).await, before);

    let (longest, topic) = ("ș".repeat(300), "ț".repeat(40));
    let saved = service::save(db, owner, Some(&topic), &longest, Private).await;
    assert_eq!(saved.unwrap().text, longest);
    let saved = service::save(db, owner, Some(" \n"), "No topic", Private).await;
    assert_eq!(saved.unwrap().topic, "");
}

#[tokio::test]
async fn a_user_has_at_most_500_memories() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    for number in 0..500 {
        let visibility = if number % 2 == 0 { Private } else { Shared };
        save(&family, owner, &format!("Fact {number}"), visibility).await;
    }
    let before = state(&family).await;
    let refused = service::save(db, owner, None, "One more", Private).await;
    assert_eq!(outcome(refused), "invalid");
    assert_eq!(state(&family).await, before);

    save(&family, &family.member, "Of someone else", Private).await;
    let some = service::list(db, owner, "", None, None).await.unwrap();
    assert_eq!((some.memories.len(), some.has_more), (50, true));
    let most = service::list(db, owner, "", None, Some(1000))
        .await
        .unwrap();
    assert_eq!((most.memories.len(), most.has_more), (100, true));
}

#[tokio::test]
async fn a_search_finds_only_what_the_actor_can_see() {
    let family = Family::new().await;
    let (owner, member) = (&family.owner, &family.member);
    save(&family, owner, "Secret gift", Private).await;
    save(&family, owner, "Common gift", Shared).await;

    assert_eq!(found(&family, owner, "secret gift").await, ["Secret gift"]);
    for other in [member, &family.admin] {
        assert!(found(&family, other, "Secret gift").await.is_empty());
        assert_eq!(found(&family, other, "gift").await, ["Common gift"]);
        assert_eq!(found(&family, other, "").await, ["Common gift"]);
    }
}

#[tokio::test]
async fn a_search_needs_all_the_words_and_reads_them_literally() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let school = service::save(
        db,
        owner,
        Some("Școală"),
        "ȘTEFAN learns 100% online",
        Shared,
    );
    school.await.unwrap();
    save(&family, owner, "Wi-Fi is home_net \"5G\"", Shared).await;

    let school = ["ȘTEFAN learns 100% online"];
    // The last one has the comma below as a separate character.
    for query in [
        "ștefan",
        "ȘCOALĂ",
        " online  școală ",
        "0%",
        "s\u{326}tefan",
    ] {
        assert_eq!(found(&family, owner, query).await, school, "{query}");
    }
    for query in ["_", "E_N", "\"5g\"", "home_net wi-fi"] {
        let wifi = ["Wi-Fi is home_net \"5G\""];
        assert_eq!(found(&family, owner, query).await, wifi, "{query}");
    }
    for query in ["ștefan home_net", "l%s", "o_line", "%%", "' OR 1=1 --"] {
        assert!(found(&family, owner, query).await.is_empty(), "{query}");
    }
    let longest = "learns ".repeat(20);
    assert_eq!(found(&family, owner, &longest).await, school);
    let refused = service::list(db, owner, &(longest + "learns"), None, None).await;
    assert_eq!(outcome(refused), "invalid");
}

#[tokio::test]
async fn a_search_can_be_limited_to_one_visibility() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    save(&family, owner, "Secret gift", Private).await;
    save(&family, owner, "Common gift", Shared).await;
    save(&family, owner, "Common car", Shared).await;

    for (actor, query, visibility, expected) in [
        (owner, "gift", Private, &["Secret gift"][..]),
        (owner, "gift", Shared, &["Common gift"]),
        (owner, "", Shared, &["Common car", "Common gift"]),
        (member, "", Private, &[]),
        (member, "gift", Shared, &["Common gift"]),
    ] {
        let page = service::list(db, actor, query, Some(visibility), None).await;
        let memories = page.unwrap().memories.into_iter();
        let texts: Vec<_> = memories.map(|memory| memory.text).collect();
        assert_eq!(texts, expected, "{query} {visibility:?}");
    }

    let longest = "ș".repeat(200);
    assert!(found(&family, owner, &longest).await.is_empty());
    let refused = service::list(db, owner, &(longest + "ș"), None, None).await;
    assert_eq!(outcome(refused), "invalid");
}

#[tokio::test]
async fn the_last_changed_come_first() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let first = save(&family, owner, "One", Private).await.id;
    save(&family, owner, "Two", Private).await;
    save(&family, owner, "Three", Private).await;
    let earlier = "UPDATE memories SET updated_at = 1000";
    family.app.execute(earlier).await;
    assert_eq!(found(&family, owner, "").await, ["Three", "Two", "One"]);

    let updated = service::update(db, owner, &first, 1, text("First")).await;
    updated.unwrap();
    assert_eq!(found(&family, owner, "").await, ["First", "Three", "Two"]);
    for (limit, count, has_more) in [(0, 1, true), (2, 2, true), (3, 3, false)] {
        let page = service::list(db, owner, "", None, Some(limit))
            .await
            .unwrap();
        assert_eq!((page.memories.len(), page.has_more), (count, has_more));
    }
}

#[tokio::test]
async fn a_deleted_memory_leaves_nothing_behind() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = save(&family, owner, "Gone", Private).await.id;
    save(&family, owner, "Kept", Private).await;
    service::delete(db, owner, &id).await.unwrap();

    let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM memories WHERE id = ?");
    assert_eq!(count.bind(&id).fetch_one(db).await.unwrap(), 0);
    assert_eq!(found(&family, owner, "").await, ["Kept"]);
    let again = service::delete(db, owner, &id).await;
    assert_eq!(outcome(again), "not found");
}

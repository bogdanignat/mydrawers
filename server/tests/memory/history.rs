//! The old versions of memories, and what they must not reveal.

use mydrawers::memory::{
    model::{
        MemoryUpdate,
        Visibility::{Private, Shared},
    },
    service,
};

use crate::{
    common::family::{Family, through_mcp},
    fact, found, outcome, save_one, state, text, topic, visibility,
};

#[tokio::test]
async fn the_owner_reads_every_version_the_newest_first() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = save_one(db, owner, Some("Food"), "No nuts", Shared).await;
    let id = id.unwrap().id;
    save_one(db, owner, None, "Another", Shared).await.unwrap();
    let app = through_mcp(&family.member);
    for (actor, version, update) in [
        (&app, 1, text("No peanuts")),
        (&family.admin, 2, visibility(Private)),
    ] {
        let updated = service::update(db, actor, &id, version, update).await;
        assert_eq!(updated.unwrap(), version + 1);
    }

    let history = service::history(db, owner, &id, None).await.unwrap();
    assert!(!history.has_more);
    let expected = [
        (3, true, "No peanuts", Private, &family.admin),
        (2, false, "No peanuts", Shared, &app),
        (1, false, "No nuts", Shared, owner),
    ];
    assert_eq!(history.memories.len(), expected.len());
    for (memory, (version, is_current, text, visibility, actor)) in
        history.memories.iter().zip(expected)
    {
        assert_eq!((memory.version, memory.is_current), (version, is_current));
        assert_eq!((&*memory.text, memory.visibility), (text, visibility));
        assert_eq!((&memory.id, &*memory.owner_name), (&id, "Ana"));
        assert_eq!(memory.last_actor, *actor);
    }
    let newest = service::history(db, owner, &id, Some(1)).await.unwrap();
    assert_eq!((newest.memories[0].version, newest.has_more), (3, true));
    let missing = service::history(db, owner, "missing", None).await;
    assert_eq!(outcome(missing), "not found");
}

#[tokio::test]
async fn a_memory_made_private_is_not_found_through_its_shared_versions() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = save_one(db, owner, None, "Old gift", Shared).await;
    let id = id.unwrap().id;
    save_one(db, owner, None, "Common", Shared).await.unwrap();
    for (actor, version, update) in [
        (&family.member, 1, text("New gift")),
        (&family.admin, 2, visibility(Private)),
    ] {
        let updated = service::update(db, actor, &id, version, update).await;
        assert_eq!(updated.unwrap(), version + 1);
    }

    let before = state(&family).await;
    for other in [&family.member, &family.admin] {
        for query in ["old", "gift"] {
            assert!(found(&family, other, query).await.is_empty(), "{query}");
        }
        for visibility in [None, Some(Shared)] {
            let page = service::list(db, other, "", visibility, Some(1)).await;
            let page = page.unwrap();
            assert_eq!((page.memories.len(), page.has_more), (1, false));
            assert_eq!(page.memories[0].text, "Common");
        }
        let history = service::history(db, other, &id, None).await;
        assert_eq!(outcome(history), "not found");
        for version in [1, 2, 3] {
            let updated = service::update(db, other, &id, version, text("x")).await;
            assert_eq!(outcome(updated), "not found");
            let deleted = service::delete(db, other, &id, version).await;
            assert_eq!(outcome(deleted), "not found");
        }
    }
    assert_eq!(state(&family).await, before);

    // The owner finds only what it says now.
    assert!(found(&family, owner, "old").await.is_empty());
    assert_eq!(found(&family, owner, "gift").await, ["New gift"]);
    let new = vec![fact("", "New gift", Shared)];
    let saved = service::save(db, &family.member, new).await.unwrap();
    assert!(!saved[0].already_existed);
}

#[tokio::test]
async fn a_private_memory_never_becomes_shared() {
    let family = Family::new().await;
    let (db, admin) = (family.db(), &family.admin);
    let private = save_one(db, admin, None, "Always private", Private).await;
    let unshared = save_one(db, admin, None, "Once shared", Shared).await;
    let (private, unshared) = (private.unwrap().id, unshared.unwrap().id);
    let updated = service::update(db, admin, &unshared, 1, visibility(Private)).await;
    assert_eq!(updated.unwrap(), 2);

    let before = state(&family).await;
    for (id, version) in [(private, 1), (unshared, 2)] {
        for update in [
            visibility(Shared),
            MemoryUpdate {
                visibility: Some(Shared),
                ..text("Changed")
            },
        ] {
            let refused = service::update(db, admin, &id, version, update).await;
            let message = refused.unwrap_err().to_string();
            assert!(message.contains("memory_save"), "{message}");
        }
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_memory_has_at_most_100_versions_and_can_still_be_made_private() {
    let family = Family::new().await;
    let (db, owner, admin) = (family.db(), &family.owner, &family.admin);
    let id = save_one(db, owner, None, "Fact", Shared).await;
    let id = id.unwrap().id;
    // As after an upgrade, when the versions before this one are lost: the limit is on what is kept.
    family
        .app
        .execute("UPDATE memory_versions SET version = 500")
        .await;
    for version in 500..599 {
        let updated = service::update(db, owner, &id, version, text(&format!("Fact {version}")));
        assert_eq!(updated.await.unwrap(), version + 1);
    }

    let before = state(&family).await;
    for update in [text("One more"), topic("One more")] {
        let refused = service::update(db, owner, &id, 599, update).await;
        let message = refused.unwrap_err().to_string();
        assert!(message.contains("100 versions"), "{message}");
    }
    let same = service::update(db, owner, &id, 599, text("Fact 598")).await;
    assert_eq!(same.unwrap(), 599);
    assert_eq!(state(&family).await, before);

    let unshared = service::update(db, admin, &id, 599, visibility(Private)).await;
    assert_eq!(unshared.unwrap(), 600);
    for (limit, count, has_more) in [(None, 101, false), (Some(1000), 100, true)] {
        let history = service::history(db, owner, &id, limit).await.unwrap();
        assert_eq!(
            (history.memories.len(), history.has_more),
            (count, has_more)
        );
    }
    let refused = service::update(db, owner, &id, 600, text("One more")).await;
    assert_eq!(outcome(refused), "invalid");
}

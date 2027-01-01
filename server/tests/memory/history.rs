//! The old versions of memories, and what they must not reveal.

use mydrawers::memory::{
    model::Visibility::{Private, Shared},
    service,
};

use crate::{common::family::Family, fact, found, outcome, save_one, state, text, visibility};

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
        let page = service::list(db, other, "", Some(Shared), Some(1)).await;
        let page = page.unwrap();
        assert_eq!((&*page.memories[0].text, page.has_more), ("Common", false));
        let history = service::history(db, other, &id, None).await;
        assert_eq!(outcome(history), "not found");
        let updated = service::update(db, other, &id, 3, text("x")).await;
        assert_eq!(outcome(updated), "not found");
        let deleted = service::delete(db, other, &id, 3).await;
        assert_eq!(outcome(deleted), "not found");
    }
    // Not even its owner can share it again.
    let shared = service::update(db, owner, &id, 3, visibility(Shared)).await;
    assert_eq!(outcome(shared), "invalid");
    assert_eq!(state(&family).await, before);

    let new = vec![fact("", "New gift", Shared)];
    let saved = service::save(db, &family.member, new).await.unwrap();
    assert!(!saved[0].already_existed);
}

#[tokio::test]
async fn a_memory_has_at_most_100_versions_and_can_still_be_made_private() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = save_one(db, owner, None, "Fact", Shared).await;
    let id = id.unwrap().id;
    // As after an upgrade, when the versions before this one are lost: the limit is on what is kept.
    let upgraded = "UPDATE memory_versions SET version = 500";
    family.app.execute(upgraded).await;
    for version in 500..599 {
        let updated = service::update(db, owner, &id, version, text(&format!("Fact {version}")));
        assert_eq!(updated.await.unwrap(), version + 1);
    }

    let before = state(&family).await;
    let refused = service::update(db, owner, &id, 599, text("One more")).await;
    assert_eq!(outcome(refused), "invalid");
    assert_eq!(state(&family).await, before);

    let unshared = service::update(db, &family.admin, &id, 599, visibility(Private)).await;
    assert_eq!(unshared.unwrap(), 600);
    let history = service::history(db, owner, &id, None).await.unwrap();
    assert_eq!((history.memories.len(), history.has_more), (101, false));
}

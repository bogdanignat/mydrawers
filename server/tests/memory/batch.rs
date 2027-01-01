//! Saving many memories in one call.

use mydrawers::memory::{
    model::{
        Actor, Content,
        Visibility::{Private, Shared},
    },
    service,
};

use crate::{common::family::Family, fact, outcome, save_one, state, text};

/// For each fact, whether it was already there.
async fn existed(family: &Family, actor: &Actor, new: Vec<Content>) -> Vec<bool> {
    let saved = service::save(family.db(), actor, new).await.unwrap();
    saved.iter().map(|one| one.already_existed).collect()
}

fn numbered(count: usize) -> Vec<Content> {
    let facts = (0..count).map(|number| fact("", &format!("Fact {number}"), Private));
    facts.collect()
}

#[tokio::test]
async fn a_batch_is_saved_as_a_whole_or_not_at_all() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    for bad in [
        fact("", "two\nlines", Shared),
        fact("", &"ș".repeat(301), Shared),
        fact(&"ș".repeat(41), "Fact", Shared),
    ] {
        let new = vec![fact("Food", "No nuts", Shared), bad];
        let refused = service::save(db, owner, new).await;
        let message = refused.as_ref().unwrap_err().to_string();
        assert!(message.starts_with("memories[1]: The t"), "{message}");
        assert_eq!(outcome(refused), "invalid");
    }
    for size in [0, 21] {
        let refused = service::save(db, owner, numbered(size)).await;
        assert_eq!(outcome(refused), "invalid", "{size}");
    }
    assert_eq!(state(&family).await, "");

    let saved = service::save(db, owner, numbered(20)).await.unwrap();
    let texts: Vec<_> = saved.iter().map(|one| one.memory.text.clone()).collect();
    let sent: Vec<_> = numbered(20).into_iter().map(|one| one.text).collect();
    assert_eq!(texts, sent);
    assert!(saved.iter().all(|one| one.memory.version == 1));
}

#[tokio::test]
async fn the_same_fact_is_saved_only_once() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let school = save_one(db, owner, Some("Școală"), "Bea walks", Shared).await;
    let school = school.unwrap();

    let new = vec![
        fact("Food", "No nuts", Private),
        fact(" ȘCOALĂ ", "bea WALKS ", Shared),
        fact("food", "NO NUTS", Private),
        // Another visibility, another topic, and the same words divided in another way.
        fact("Food", "No nuts", Shared),
        fact("", "No nuts", Private),
        fact("Food No", "nuts", Private),
    ];
    let saved = service::save(db, member, new.clone()).await.unwrap();
    let existed_before: Vec<_> = saved.iter().map(|one| one.already_existed).collect();
    assert_eq!(existed_before, [false, true, true, false, false, false]);
    assert_eq!(saved[1].memory.id, school.id);
    assert_eq!(saved[1].memory.text, "Bea walks");
    assert_eq!(saved[2].memory.id, saved[0].memory.id);

    let before = state(&family).await;
    assert_eq!(existed(&family, member, new).await, [true; 6]);
    assert_eq!(state(&family).await, before);

    // What a memory said before is not there any more.
    let changed = service::update(db, owner, &school.id, 1, text("Bea takes the bus")).await;
    assert_eq!(changed.unwrap(), 2);
    let again = vec![fact("Școală", "Bea walks", Shared)];
    assert_eq!(existed(&family, owner, again).await, [false]);
}

#[tokio::test]
async fn a_private_memory_of_another_member_is_never_revealed() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    for (other, text) in [
        (&family.member, "Secret gift"),
        (&family.admin, "Secret trip"),
    ] {
        let secret = save_one(db, owner, None, text, Private).await.unwrap();
        for visibility in [Private, Shared] {
            let saved = service::save(db, other, vec![fact("", text, visibility)]).await;
            let saved = saved.unwrap().remove(0);
            assert!(!saved.already_existed, "{text}");
            assert_ne!(saved.memory.id, secret.id);
            assert_eq!(saved.memory.owner_id, other.user.id);
        }
    }
}

#[tokio::test]
async fn a_user_has_at_most_500_memories() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let facts = numbered(501);
    for batch in facts[..499].chunks(20) {
        service::save(db, owner, batch.to_vec()).await.unwrap();
    }
    // More versions do not count.
    let first = service::list(db, owner, "0", None, Some(1)).await.unwrap();
    let changed = service::update(db, owner, &first.memories[0].id, 1, text("Changed")).await;
    assert_eq!(changed.unwrap(), 2);

    let before = state(&family).await;
    let refused = service::save(db, owner, facts[499..].to_vec()).await;
    let message = refused.unwrap_err().to_string();
    assert!(message.contains("only 1 more will fit"), "{message}");
    assert!(
        message.contains("Nothing in this call was saved"),
        "{message}"
    );
    assert_eq!(state(&family).await, before);

    // Only what is new counts, also when nothing more fits.
    let last = vec![facts[1].clone(), facts[499].clone(), facts[499].clone()];
    let saved = existed(&family, owner, last.clone()).await;
    assert_eq!(saved, [true, false, true]);
    assert_eq!(existed(&family, owner, last).await, [true; 3]);
    let refused = service::save(db, owner, vec![facts[500].clone()]).await;
    let message = refused.unwrap_err().to_string();
    assert!(message.contains("only 0 more will fit"), "{message}");
    assert_eq!(
        family.app.number("SELECT COUNT(*) FROM memories").await,
        500
    );

    save_one(db, &family.member, None, "Of someone else", Private)
        .await
        .unwrap();
    for (limit, count) in [(None, 50), (Some(0), 1), (Some(1000), 100)] {
        let page = service::list(db, owner, "", None, limit).await.unwrap();
        assert_eq!((page.memories.len(), page.has_more), (count, true));
    }
}

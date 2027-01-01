//! Saving many memories in one call.

use mydrawers::memory::{
    model::{
        Content,
        Visibility::{Private, Shared},
    },
    service,
};

use crate::{common::family::Family, fact, outcome, save_one, state};

fn numbered(count: usize) -> Vec<Content> {
    let facts = (0..count).map(|number| fact("", &format!("Fact {number}"), Private));
    facts.collect()
}

#[tokio::test]
async fn a_batch_is_saved_as_a_whole_or_not_at_all() {
    let family = Family::new().await;
    let bad = vec![fact("", "Good", Shared), fact("", "two\nlines", Shared)];
    for new in [bad, numbered(0), numbered(21)] {
        let refused = service::save(family.db(), &family.owner, new).await;
        assert_eq!(outcome(refused), "invalid");
    }
    assert_eq!(state(&family).await, "");
}

#[tokio::test]
async fn only_the_same_fact_is_not_saved_again() {
    let family = Family::new().await;
    let new = vec![
        fact("Școală", "No nuts", Private),
        fact(" ȘCOALĂ ", "NO nuts ", Private),
        // Another visibility, another topic, and the same words divided in another way.
        fact("Școală", "No nuts", Shared),
        fact("", "No nuts", Private),
        fact("Școală No", "nuts", Private),
    ];
    let saved = service::save(family.db(), &family.owner, new).await;
    let saved = saved.unwrap();
    let existed: Vec<_> = saved.iter().map(|one| one.already_existed).collect();
    assert_eq!(existed, [false, true, false, false, false]);
    assert_eq!(saved[1].memory.id, saved[0].memory.id);
}

#[tokio::test]
async fn a_private_memory_of_another_member_is_never_revealed() {
    let family = Family::new().await;
    let db = family.db();
    let secret = save_one(db, &family.owner, None, "Secret gift", Private).await;
    let secret = secret.unwrap().id;
    for other in [&family.member, &family.admin] {
        let same = vec![fact("", "Secret gift", Private)];
        let saved = service::save(db, other, same).await.unwrap();
        assert!(!saved[0].already_existed);
        assert_ne!(saved[0].memory.id, secret);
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
    let before = state(&family).await;
    let refused = service::save(db, owner, facts[499..].to_vec()).await;
    assert_eq!(outcome(refused), "invalid");
    assert_eq!(state(&family).await, before);
    let last = service::save(db, owner, vec![facts[499].clone()]).await;
    assert_eq!(outcome(last), "ok");

    let other = save_one(db, &family.member, None, "Of someone else", Private).await;
    assert_eq!(outcome(other), "ok");
    for (limit, count) in [(None, 50), (Some(0), 1), (Some(1000), 100)] {
        let page = service::list(db, owner, "", None, limit).await.unwrap();
        assert_eq!((page.memories.len(), page.has_more), (count, true));
    }
}

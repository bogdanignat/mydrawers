use mydrawers::memory::{
    Error,
    model::{
        Actor, Memory,
        Visibility::{self, Private, Shared},
    },
    service,
};

use crate::{
    common::family::{Family, through_mcp},
    found, outcome, save_one, state, text, topic,
};

async fn save(family: &Family, actor: &Actor, text: &str, visibility: Visibility) -> Memory {
    let saved = save_one(family.db(), actor, None, text, visibility).await;
    saved.unwrap()
}

#[tokio::test]
async fn a_change_records_who_made_it_and_raises_the_version() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let saved = save_one(db, owner, Some(" Food "), " No nuts ", Shared).await;
    let saved = saved.unwrap();
    assert_eq!((&*saved.topic, &*saved.text), ("Food", "No nuts"));
    assert_eq!((saved.version, &*saved.owner_name), (1, "Ana"));
    assert_eq!(
        (&saved.owner_id, saved.visibility),
        (&owner.user.id, Shared)
    );
    assert_eq!(saved.last_actor, *owner);

    let app = through_mcp(&family.member);
    let first = state(&family).await;
    let version = service::update(db, &app, &saved.id, 1, text("No peanuts")).await;
    assert_eq!(version.unwrap(), 2);
    // The old row is still there, exactly as it was.
    assert!(state(&family).await.starts_with(&format!("{first}\n")));
    let page = service::list(db, owner, "", None, None).await.unwrap();
    let changed = &page.memories[0];
    assert_eq!((&*changed.topic, &*changed.text), ("Food", "No peanuts"));
    assert_eq!((changed.version, &*changed.owner_name), (2, "Ana"));
    assert_eq!(
        (&changed.owner_id, changed.is_current),
        (&owner.user.id, true)
    );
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
        let saved = save_one(db, owner, None, bad, Private).await;
        assert_eq!(outcome(saved), "invalid", "{bad:?}");
        let updated = service::update(db, owner, &id, 1, text(bad)).await;
        assert_eq!(outcome(updated), "invalid", "{bad:?}");
    }
    for bad in [&*"ș".repeat(41), "two\nlines", "a\u{7}bell"] {
        let saved = save_one(db, owner, Some(bad), "Fact", Private).await;
        assert_eq!(outcome(saved), "invalid", "{bad:?}");
        let updated = service::update(db, owner, &id, 1, topic(bad)).await;
        assert_eq!(outcome(updated), "invalid", "{bad:?}");
    }
    assert_eq!(state(&family).await, before);

    let (longest, topic) = ("ș".repeat(300), "ț".repeat(40));
    let saved = save_one(db, owner, Some(&topic), &longest, Private).await;
    assert_eq!(saved.unwrap().text, longest);
    let saved = save_one(db, owner, Some(" \n"), "No topic", Private).await;
    assert_eq!(saved.unwrap().topic, "");
}

#[tokio::test]
async fn a_search_finds_only_what_the_actor_can_see() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    save(&family, owner, "Secret gift", Private).await;
    save(&family, owner, "Common gift", Shared).await;

    assert_eq!(found(&family, owner, "secret gift").await, ["Secret gift"]);
    for other in [member, &family.admin] {
        assert!(found(&family, other, "Secret gift").await.is_empty());
        assert_eq!(found(&family, other, "gift").await, ["Common gift"]);
        assert_eq!(found(&family, other, "").await, ["Common gift"]);
        let private = service::list(db, other, "", Some(Private), None).await;
        assert!(private.unwrap().memories.is_empty());
    }
}

#[tokio::test]
async fn a_search_needs_all_the_words_and_reads_them_literally() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let school = save_one(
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
    for query in [" online  ȘCOALĂ ", "0%", "s\u{326}tefan"] {
        assert_eq!(found(&family, owner, query).await, school, "{query}");
    }
    for query in ["_", "\"5g\""] {
        let wifi = ["Wi-Fi is home_net \"5G\""];
        assert_eq!(found(&family, owner, query).await, wifi, "{query}");
    }
    for query in ["ștefan home_net", "l%s", "o_line", "' OR 1=1 --"] {
        assert!(found(&family, owner, query).await.is_empty(), "{query}");
    }
    // At most 20 words and 200 characters.
    for (longest, more) in [("learns ".repeat(20), "learns"), ("ș".repeat(200), "ș")] {
        let allowed = service::list(db, owner, &longest, None, None).await;
        assert_eq!(outcome(allowed), "ok");
        let refused = service::list(db, owner, &(longest + more), None, None).await;
        assert_eq!(outcome(refused), "invalid");
    }
}

#[tokio::test]
async fn of_two_changes_of_the_same_version_only_one_is_saved() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = save(&family, owner, "Fact", Shared).await.id;
    let (first, second) = tokio::join!(
        service::update(db, owner, &id, 1, text("First")),
        service::update(db, &family.member, &id, 1, text("Second")),
    );
    let mut outcomes = [outcome(first), outcome(second)];
    outcomes.sort();
    assert_eq!(outcomes, ["conflict", "ok"]);
    let history = service::history(db, owner, &id, None).await.unwrap();
    assert_eq!(history.memories.len(), 2);
}

#[tokio::test]
async fn a_deleted_memory_leaves_nothing_behind() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let kept = save(&family, owner, "Kept", Private).await.id;
    let changed = service::update(db, owner, &kept, 1, text("Still kept")).await;
    assert_eq!(changed.unwrap(), 2);
    let others = state(&family).await;

    let id = save(&family, owner, "Gone", Private).await.id;
    let changed = service::update(db, owner, &id, 1, text("Gone soon")).await;
    assert_eq!(changed.unwrap(), 2);
    let before = state(&family).await;
    let stale = service::delete(db, owner, &id, 1).await;
    assert_eq!(outcome(stale), "conflict");
    assert_eq!(state(&family).await, before);

    service::delete(db, owner, &id, 2).await.unwrap();
    assert_eq!(state(&family).await, others);
    let versions = "SELECT COUNT(*) FROM memory_versions";
    assert_eq!(family.app.number(versions).await, 2);
    let again = service::delete(db, owner, &id, 2).await;
    assert_eq!(outcome(again), "not found");
}

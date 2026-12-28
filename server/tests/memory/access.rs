use mydrawers::{
    memory::{
        Error, Result,
        model::{
            Actor, MemoryUpdate,
            Visibility::{Private, Shared},
        },
        service,
    },
    repo::{members, users::Role},
};

use crate::{common::family::Family, outcome, state};

const OK: &str = "ok";
/// Allowed, but there is nothing to change.
const SAME: &str = "ok, as it was";
const NO: &str = "forbidden";
const NONE: &str = "not found";

/// The owner on his shared and his private memory, then the member and the admin on the shared one,
/// then both of them on the private one, then the admin on a shared memory of his own.
const RULES: &[(&str, [&str; 7])] = &[
    ("see", [SAME, SAME, SAME, SAME, NONE, NONE, SAME]),
    ("change the text", [OK, OK, OK, OK, NONE, NONE, OK]),
    ("change the topic", [OK, OK, OK, OK, NONE, NONE, OK]),
    ("share", [SAME, OK, SAME, SAME, NONE, NONE, SAME]),
    ("unshare", [NO, SAME, NO, OK, NONE, NONE, OK]),
    ("change and unshare", [NO, OK, NO, OK, NONE, NONE, OK]),
    ("delete", [NO, OK, NO, OK, NONE, NONE, OK]),
];

async fn attempt(
    family: &Family,
    actor: &Actor,
    operation: &str,
    id: &str,
    version: i64,
) -> Result<()> {
    let db = family.db();
    let text = || Some("Bea takes the bus".to_owned());
    let update = match operation {
        "see" => {
            let page = service::list(db, actor, "", None, None).await?;
            let found = page.memories.iter().any(|memory| memory.id == id);
            return found.then_some(()).ok_or(Error::NotFound);
        }
        "delete" => return service::delete(db, actor, id).await,
        "change the text" => MemoryUpdate {
            text: text(),
            ..MemoryUpdate::default()
        },
        "change the topic" => MemoryUpdate {
            topic: Some("Transport".to_owned()),
            ..MemoryUpdate::default()
        },
        "share" => MemoryUpdate {
            visibility: Some(Shared),
            ..MemoryUpdate::default()
        },
        "unshare" => MemoryUpdate {
            visibility: Some(Private),
            ..MemoryUpdate::default()
        },
        "change and unshare" => MemoryUpdate {
            text: text(),
            visibility: Some(Private),
            ..MemoryUpdate::default()
        },
        _ => unreachable!("{operation}"),
    };
    let updated = service::update(db, actor, id, version, update).await;
    updated.map(drop)
}

#[tokio::test]
async fn every_operation_follows_the_access_rules() {
    let family = Family::new().await;
    let (owner, member, admin) = (&family.owner, &family.member, &family.admin);
    let columns = [
        (owner, owner, Shared),
        (owner, owner, Private),
        (member, owner, Shared),
        (admin, owner, Shared),
        (member, owner, Private),
        (admin, owner, Private),
        (admin, admin, Shared),
    ];
    for (operation, expected) in RULES {
        for ((actor, owner, visibility), expected) in columns.iter().zip(expected) {
            // Those of the other cells would fill the page that `see` reads.
            family.app.execute("DELETE FROM memories").await;
            let saved = service::save(family.db(), owner, Some("School"), "Bea walks", *visibility);
            let id = saved.await.unwrap().id;
            let (who, whose) = (&actor.label, &owner.label);
            let cell = format!("{operation}: {who} on a {visibility:?} memory of {whose}");

            let old = state(&family).await;
            if *expected == NONE {
                // A wrong version must not reveal that the memory exists.
                let stale = attempt(&family, actor, operation, &id, 99).await;
                assert_eq!(outcome(stale), NONE, "{cell}");
            }
            let result = outcome(attempt(&family, actor, operation, &id, 1).await);
            let result = match result == OK && state(&family).await == old {
                true => SAME,
                false => result,
            };
            assert_eq!(result, *expected, "{cell}");
            if *expected != OK {
                assert_eq!(state(&family).await, old, "{cell}");
            }
        }
    }
}

#[tokio::test]
async fn a_disabled_user_writes_nothing() {
    let family = Family::new().await;
    let (db, member) = (family.db(), &family.member);
    let private = service::save(db, member, None, "Own", Private).await;
    let shared = service::save(db, member, None, "Common", Shared).await;
    let ids = [private.unwrap().id, shared.unwrap().id];
    assert!(members::disable(db, &member.user.id).await.unwrap());

    let before = state(&family).await;
    for (operation, _) in RULES.iter().filter(|(operation, _)| *operation != "see") {
        for id in &ids {
            let refused = attempt(&family, member, operation, id, 1).await;
            assert_eq!(outcome(refused), NO, "{operation}");
        }
    }
    let saved = service::save(db, member, None, "New", Private).await;
    assert_eq!(outcome(saved), NO);
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_demoted_admin_has_only_the_rights_of_a_member() {
    let family = Family::new().await;
    let (db, admin) = (family.db(), &family.admin);
    let of_owner = service::save(db, &family.owner, None, "Common", Shared).await;
    let own = service::save(db, admin, None, "Own", Shared).await;
    let ids = [of_owner.unwrap().id, own.unwrap().id];
    let demoted = members::set_role(db, &admin.user.id, Role::Member).await;
    assert!(demoted.unwrap());

    let before = state(&family).await;
    for id in &ids {
        for operation in ["unshare", "change and unshare", "delete"] {
            let refused = attempt(&family, admin, operation, id, 1).await;
            assert_eq!(outcome(refused), NO, "{operation}");
        }
    }
    assert_eq!(state(&family).await, before);
    let allowed = attempt(&family, admin, "change the text", &ids[0], 1).await;
    assert_eq!(outcome(allowed), OK);
}

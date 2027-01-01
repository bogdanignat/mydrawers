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

use crate::{common::family::Family, outcome, save_one, state, text, visibility};

const OK: &str = "ok";
/// Allowed, but there is nothing to change.
const SAME: &str = "ok, as it was";
const NO: &str = "forbidden";
const NONE: &str = "not found";
/// Nobody may do it.
const BAD: &str = "invalid";

/// They do not take a version.
const READS: [&str; 2] = ["see", "read the history"];

/// The owner on his shared and his private memory, then the member and the admin on the shared one,
/// then both of them on the private one, then the admin on a shared memory of his own.
const RULES: &[(&str, [&str; 7])] = &[
    ("see", [SAME, SAME, SAME, SAME, NONE, NONE, SAME]),
    ("read the history", [SAME, SAME, NO, NO, NONE, NONE, SAME]),
    ("change the text", [OK, OK, OK, OK, NONE, NONE, OK]),
    ("share", [SAME, BAD, SAME, SAME, NONE, NONE, SAME]),
    ("unshare", [NO, SAME, NO, OK, NONE, NONE, OK]),
    ("change and share", [OK, BAD, OK, OK, NONE, NONE, OK]),
    ("change and unshare", [NO, OK, NO, BAD, NONE, NONE, BAD]),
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
    let rewrite = || text("Bea takes the bus");
    let update = match operation {
        "see" => {
            let page = service::list(db, actor, "", None, None).await?;
            let found = page.memories.iter().any(|memory| memory.id == id);
            return found.then_some(()).ok_or(Error::NotFound);
        }
        "read the history" => return service::history(db, actor, id, None).await.map(drop),
        "delete" => return service::delete(db, actor, id, version).await,
        "change the text" => rewrite(),
        "share" => visibility(Shared),
        "unshare" => visibility(Private),
        "change and share" => MemoryUpdate {
            visibility: Some(Shared),
            ..rewrite()
        },
        "change and unshare" => MemoryUpdate {
            visibility: Some(Private),
            ..rewrite()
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
            let saved = save_one(family.db(), owner, Some("School"), "Bea walks", *visibility);
            let id = saved.await.unwrap().id;
            let (who, whose) = (&actor.label, &owner.label);
            let cell = format!("{operation}: {who} on a {visibility:?} memory of {whose}");

            let old = state(&family).await;
            if !READS.contains(operation) {
                // A wrong version must not reveal that the memory exists.
                let expected = match *expected {
                    NO | NONE => *expected,
                    _ => "conflict",
                };
                let stale = attempt(&family, actor, operation, &id, 99).await;
                assert_eq!(outcome(stale), expected, "{cell}");
                assert_eq!(state(&family).await, old, "{cell}");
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
    let private = save_one(db, member, None, "Own", Private).await;
    let shared = save_one(db, member, None, "Common", Shared).await;
    let ids = [private.unwrap().id, shared.unwrap().id];
    assert!(members::disable(db, &member.user.id).await.unwrap());

    let before = state(&family).await;
    for (operation, _) in RULES.iter().filter(|(name, _)| !READS.contains(name)) {
        for id in &ids {
            let refused = attempt(&family, member, operation, id, 1).await;
            assert_eq!(outcome(refused), NO, "{operation}");
        }
    }
    let saved = save_one(db, member, None, "New", Private).await;
    assert_eq!(outcome(saved), NO);
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_demoted_admin_has_only_the_rights_of_a_member() {
    let family = Family::new().await;
    let (db, admin) = (family.db(), &family.admin);
    let of_owner = save_one(db, &family.owner, None, "Common", Shared).await;
    let own = save_one(db, admin, None, "Own", Shared).await;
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

use mydrawers::{
    drawers::{
        Error, Result, items,
        model::{
            Actor, DrawerUpdate, ItemFilter,
            Visibility::{Private, Shared},
        },
        service,
    },
    repo::{members, users::Role},
};
use serde_json::json;

use crate::{add, common::family::Family, drawer, outcome, spec, state, titled};

const OK: &str = "ok";
/// Allowed, but there is nothing to change.
const SAME: &str = "ok, as it was";
const NO: &str = "forbidden";
const NONE: &str = "not found";
/// Everyone already sees the drawer.
const BAD: &str = "invalid";

/// The owner on his shared and his private drawer, then the member and the admin on the shared one,
/// then both of them on the private one, then the admin on a shared drawer of his own, then the member and
/// the admin on a private drawer whose owner has chosen them.
const RULES: &[(&str, [&str; 9])] = &[
    (
        "see",
        [SAME, SAME, SAME, SAME, NONE, NONE, SAME, SAME, SAME],
    ),
    (
        "read",
        [SAME, SAME, SAME, SAME, NONE, NONE, SAME, SAME, SAME],
    ),
    ("rename", [OK, OK, NO, NO, NONE, NONE, OK, NO, NO]),
    ("set the view", [OK, OK, NO, NO, NONE, NONE, OK, NO, NO]),
    (
        "choose a member",
        [BAD, OK, NO, NO, NONE, NONE, BAD, NO, NO],
    ),
    ("share", [SAME, OK, NO, NO, NONE, NONE, SAME, NO, NO]),
    ("unshare", [OK, SAME, NO, OK, NONE, NONE, OK, NO, NO]),
    (
        "rename and unshare",
        [OK, OK, NO, NO, NONE, NONE, OK, NO, NO],
    ),
    ("delete", [OK, OK, NO, OK, NONE, NONE, OK, NO, NO]),
    (
        "list items",
        [SAME, SAME, SAME, SAME, NONE, NONE, SAME, SAME, SAME],
    ),
    (
        "read item",
        [SAME, SAME, SAME, SAME, NONE, NONE, SAME, SAME, SAME],
    ),
    ("add item", [OK, OK, OK, OK, NONE, NONE, OK, OK, OK]),
    ("change item", [OK, OK, OK, OK, NONE, NONE, OK, OK, OK]),
    ("delete item", [OK, OK, OK, OK, NONE, NONE, OK, OK, OK]),
];
/// Without raising the version of the drawer.
const CHOOSE_OTHERS: &str = "INSERT INTO drawer_members (drawer_id, user_id)
    SELECT drawers.id, users.id FROM drawers JOIN users ON users.id != drawers.owner_id";
const READS: [&str; 4] = ["see", "read", "list items", "read item"];

async fn attempt(
    family: &Family,
    actor: &Actor,
    operation: &str,
    (drawer, item): (&str, &str),
    version: i64,
) -> Result<()> {
    let db = family.db();
    let mut update = DrawerUpdate::default();
    match operation {
        "see" => {
            let drawers = service::list(db, actor).await?;
            let found = drawers.iter().any(|one| one.id == drawer);
            return found.then_some(()).ok_or(Error::NotFound("drawer"));
        }
        "read" => return service::read(db, actor, drawer).await.map(drop),
        "delete" => return service::delete(db, actor, drawer).await,
        "list items" => {
            let page = items::list(db, actor, drawer, &ItemFilter::default()).await?;
            assert_eq!(page.items[0].id, item);
            return Ok(());
        }
        "read item" => return items::read(db, actor, item).await.map(drop),
        "add item" => {
            let created = items::create(db, actor, drawer, vec![titled("Emma")]).await;
            return created.map(drop);
        }
        "change item" => {
            let updated = items::update(db, actor, item, version, titled("Emma")).await;
            return updated.map(drop);
        }
        "delete item" => return items::delete(db, actor, item).await,
        "rename" => update.name = Some("Novels".to_owned()),
        "set the view" => update.view_spec = Some(spec(json!({ "layout": "list" }))),
        "choose a member" => update.member_ids = Some(vec![family.member.user.id.clone()]),
        "share" => update.visibility = Some(Shared),
        "unshare" => update.visibility = Some(Private),
        "rename and unshare" => {
            update.name = Some("Novels".to_owned());
            update.visibility = Some(Private);
        }
        _ => unreachable!("{operation}"),
    }
    let updated = service::update(db, actor, drawer, version, update).await;
    updated.map(drop)
}

#[tokio::test]
async fn every_operation_follows_the_access_rules() {
    let family = Family::new().await;
    let (owner, member, admin) = (&family.owner, &family.member, &family.admin);
    let columns = [
        (owner, owner, Shared, false),
        (owner, owner, Private, false),
        (member, owner, Shared, false),
        (admin, owner, Shared, false),
        (member, owner, Private, false),
        (admin, owner, Private, false),
        (admin, admin, Shared, false),
        (member, owner, Private, true),
        (admin, owner, Private, true),
    ];
    for (operation, expected) in RULES {
        for ((actor, owner, visibility, chosen), expected) in columns.iter().zip(expected) {
            // Those of the other cells would reach the limit of the owner.
            family.app.execute("DELETE FROM drawers").await;
            let drawer = drawer(&family, owner, *visibility).await;
            let item = add(&family, owner, &drawer.id, titled("Ion")).await;
            if *chosen {
                family.app.execute(CHOOSE_OTHERS).await;
            }
            let ids = (&*drawer.id, &*item.id);
            let (who, whose) = (&actor.label, &owner.label);
            let cell = format!(
                "{operation}: {who} on a {visibility:?} drawer of {whose}, chosen: {chosen}"
            );

            let old = state(&family).await;
            if *expected == NONE {
                // A wrong version must not reveal that the drawer or the item exists.
                let stale = attempt(&family, actor, operation, ids, 99).await;
                assert_eq!(outcome(stale), NONE, "{cell}");
            }
            let result = outcome(attempt(&family, actor, operation, ids, 1).await);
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
    let mut ids = Vec::new();
    for visibility in [Private, Shared] {
        let drawer = drawer(&family, member, visibility).await;
        let item = add(&family, member, &drawer.id, titled("Ion")).await;
        ids.push((drawer.id, item.id));
    }
    // `member` still says what he was when the request was let in.
    assert!(members::disable(db, &member.user.id).await.unwrap());

    let before = state(&family).await;
    let writes = RULES.iter().map(|(operation, _)| operation);
    for operation in writes.filter(|operation| !READS.contains(operation)) {
        for (drawer, item) in &ids {
            let refused = attempt(&family, member, operation, (drawer, item), 1).await;
            assert_eq!(outcome(refused), NO, "{operation}");
        }
    }
    let view_spec = spec(json!({ "layout": "list" }));
    let created = service::create(db, member, "New", Private, view_spec).await;
    assert_eq!(outcome(created), NO);
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_demoted_admin_has_only_the_rights_of_a_member() {
    let family = Family::new().await;
    let admin = &family.admin;
    let drawer = drawer(&family, &family.owner, Shared).await;
    let item = add(&family, &family.owner, &drawer.id, titled("Ion")).await;
    let ids = (&*drawer.id, &*item.id);
    let demoted = members::set_role(family.db(), &admin.user.id, Role::Member).await;
    assert!(demoted.unwrap());

    let before = state(&family).await;
    for operation in ["unshare", "delete"] {
        let refused = attempt(&family, admin, operation, ids, 1).await;
        assert_eq!(outcome(refused), NO, "{operation}");
    }
    assert_eq!(state(&family).await, before);
    let allowed = attempt(&family, admin, "change item", ids, 1).await;
    assert_eq!(outcome(allowed), OK);
}

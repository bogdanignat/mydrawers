use mydrawers::{
    drawers::{
        Error, Result, comments, items,
        model::{
            Actor, DrawerUpdate, ItemFilter,
            Visibility::{Private, Shared},
        },
        service, trash,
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
    ("trash", [OK, OK, NO, OK, NONE, NONE, OK, NO, NO]),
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
    ("trash item", [OK, OK, OK, OK, NONE, NONE, OK, OK, OK]),
    (
        "read comments",
        [SAME, SAME, SAME, SAME, NONE, NONE, SAME, SAME, SAME],
    ),
    ("comment", [OK, OK, OK, OK, NONE, NONE, OK, OK, OK]),
    (
        "see the trash",
        [SAME, SAME, NONE, NONE, NONE, NONE, SAME, NONE, NONE],
    ),
    ("restore", OF_THE_OWNER),
    ("purge", OF_THE_OWNER),
    ("restore item", OF_THE_OWNER),
    ("purge item", OF_THE_OWNER),
];
/// On what is already in the trash.
const OF_THE_OWNER: [&str; 9] = [OK, OK, NONE, NONE, NONE, NONE, OK, NONE, NONE];
const TRASH_DRAWERS: &str = "UPDATE drawers SET trashed_at = 1";
const TRASH_ITEMS: &str = "UPDATE drawer_items SET trashed_at = 1";
const RESTORE_ITEMS: &str = "UPDATE drawer_items SET trashed_at = NULL";
/// Without raising the version of the drawer.
const CHOOSE_OTHERS: &str = "INSERT INTO drawer_members (drawer_id, user_id)
    SELECT drawers.id, users.id FROM drawers JOIN users ON users.id != drawers.owner_id";
const READS: [&str; 6] = [
    "see",
    "read",
    "list items",
    "read item",
    "read comments",
    "see the trash",
];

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
        "trash" => return trash::put_drawer(db, actor, drawer).await,
        "trash item" => {
            let moved = trash::put_items(db, actor, drawer, &[item.to_owned()]).await;
            return moved.map(drop);
        }
        "see the trash" => {
            let listed = trash::list(db, actor, None, None).await?;
            let found = listed.items.iter().any(|one| one.id == item);
            return found.then_some(()).ok_or(Error::NotFound("item"));
        }
        "restore" => return trash::restore_drawer(db, actor, drawer).await,
        "purge" => return trash::purge_drawer(db, actor, drawer).await,
        "restore item" => return trash::restore_item(db, actor, drawer, item).await,
        "purge item" => return trash::purge_item(db, actor, drawer, item).await,
        "list items" => {
            let page = items::list(db, actor, drawer, &ItemFilter::default()).await?;
            assert_eq!(page.items[0].id, item);
            return Ok(());
        }
        "read item" => return items::read(db, actor, item).await.map(drop),
        "read comments" => {
            let listed = comments::list(db, actor, drawer, item, None, None).await;
            return listed.map(drop);
        }
        "comment" => {
            let added = comments::add(db, actor, drawer, item, "Read it").await;
            return added.map(drop);
        }
        "add item" => {
            let created = items::create(db, actor, drawer, vec![titled("Emma")]).await;
            return created.map(drop);
        }
        "change item" => {
            let updated = items::update(db, actor, item, version, titled("Emma")).await;
            return updated.map(drop);
        }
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
            match *operation {
                "restore" | "purge" => family.app.execute(TRASH_DRAWERS).await,
                "see the trash" | "restore item" | "purge item" => {
                    family.app.execute(TRASH_ITEMS).await;
                }
                _ => {}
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
async fn what_is_in_the_trash_does_not_exist_for_other_operations() {
    let family = Family::new().await;
    let drawer = drawer(&family, &family.owner, Shared).await;
    let item = add(&family, &family.owner, &drawer.id, titled("Ion")).await;
    let ids = (&*drawer.id, &*item.id);
    let on_item = [
        "read item",
        "change item",
        "trash item",
        "read comments",
        "comment",
    ];
    let of_the_trash = [
        "see the trash",
        "restore",
        "purge",
        "restore item",
        "purge item",
    ];
    let others = RULES.iter().map(|(operation, _)| *operation);
    let others: Vec<_> = others.filter(|one| !of_the_trash.contains(one)).collect();
    for (sql, operations) in [(TRASH_ITEMS, &on_item[..]), (TRASH_DRAWERS, &others)] {
        // The drawer alone must hide an active item.
        family.app.execute(RESTORE_ITEMS).await;
        family.app.execute(sql).await;
        let before = state(&family).await;
        for actor in [&family.owner, &family.member, &family.admin] {
            for operation in operations {
                let refused = attempt(&family, actor, operation, ids, 99).await;
                assert_eq!(outcome(refused), NONE, "{}: {operation}", actor.label);
            }
        }
        assert_eq!(state(&family).await, before);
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
    for operation in ["unshare", "trash"] {
        let refused = attempt(&family, admin, operation, ids, 1).await;
        assert_eq!(outcome(refused), NO, "{operation}");
    }
    assert_eq!(state(&family).await, before);
    let allowed = attempt(&family, admin, "change item", ids, 1).await;
    assert_eq!(outcome(allowed), OK);
}

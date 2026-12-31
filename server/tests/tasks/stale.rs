//! Requests that were let in before their user was disabled or demoted.

use mydrawers::{
    db::now,
    repo::{members, users::Role},
    tasks::{
        inbox::{self, Kind},
        lists,
        model::{
            Actor, ListKind, State, TaskUpdate,
            Visibility::{Private, Shared},
        },
        people,
    },
};

use crate::{
    access::{attempt, state},
    common::family::Family,
    helpers::{add, daily, dated, mark, new_list, open, outcome},
};

#[tokio::test]
async fn a_demoted_admin_has_only_the_rights_of_a_member() {
    let family = Family::new().await;
    let admin = &family.admin;
    let list = new_list(&family, Shared, &["Milk"]).await.id;
    let task = open(&family, admin, &list).await.unwrap().remove(0).id;
    let ids = (list.as_str(), task.as_str());
    let demoted = members::set_role(family.db(), &admin.user.id, Role::Member).await;
    assert!(demoted.unwrap());

    let before = state(&family).await;
    for operation in ["archive", "unshare"] {
        let refused = attempt(&family, admin, operation, ids, false).await;
        assert_eq!(outcome(refused), "forbidden", "{operation}");
    }
    assert_eq!(state(&family).await, before);
    let allowed = attempt(&family, admin, "complete", ids, false).await;
    assert_eq!(outcome(allowed), "ok");
}

/// Everything else that the user could have changed.
async fn rest(family: &Family, actor: &Actor) -> (i64, i64, Option<String>) {
    let app = &family.app;
    let marks = app.number("SELECT COUNT(*) FROM task_occurrences").await;
    let told = "SELECT COUNT(*) FROM inbox_items WHERE acknowledged_at IS NOT NULL";
    let timezone = members::timezone(family.db(), &actor.user.id).await;
    (marks, app.number(told).await, timezone.unwrap())
}

#[tokio::test]
async fn a_disabled_user_writes_nothing() {
    let family = Family::new().await;
    let (db, member) = (family.db(), &family.member);
    let list = new_list(&family, Shared, &["Milk"]).await.id;
    let task = open(&family, member, &list).await.unwrap().remove(0).id;
    let series = TaskUpdate {
        repeat: daily(),
        ..dated("Pills", "2027-01-04", None)
    };
    let series = add(&family, member, &list, series).await;
    let item = inbox::read(db, member, None, &Kind::ALL, now())
        .await
        .unwrap()
        .items
        .remove(0);
    let own = lists::create(
        db,
        member,
        "Own",
        Private,
        ListKind::Todo,
        vec!["Tea".to_owned()],
    )
    .await;
    let own = own.unwrap().id;
    let tea = open(&family, member, &own).await.unwrap().remove(0).id;
    assert!(members::disable(db, &member.user.id).await.unwrap());

    let before = (state(&family).await, rest(&family, member).await);
    for operation in [
        "rename",
        "change the kind",
        "share",
        "unshare",
        "archive",
        "unarchive",
        "add",
        "update",
        "complete",
        "reopen",
        "trash",
        "restore",
    ] {
        for ids in [(&*list, &*task), (&*own, &*tea)] {
            let refused = attempt(&family, member, operation, ids, false).await;
            assert_eq!(outcome(refused), "forbidden", "{operation}");
        }
    }
    let created = lists::create(db, member, "New", Private, ListKind::Todo, Vec::new()).await;
    assert_eq!(outcome(created), "forbidden");
    let marked = mark(&family, member, &series, "2027-01-04", State::Done).await;
    assert_eq!(outcome(marked), "forbidden");
    let zone = people::set_timezone(db, member, "Europe/Bucharest").await;
    assert_eq!(outcome(zone), "forbidden");
    let confirmed = inbox::acknowledge(db, member, &[item.id], &Kind::ALL).await;
    assert_eq!(outcome(confirmed), "forbidden");
    let read = inbox::read(db, member, None, &Kind::ALL, now()).await;
    assert_eq!(outcome(read), "forbidden");
    assert_eq!((state(&family).await, rest(&family, member).await), before);
}

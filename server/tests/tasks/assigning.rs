//! What the inboxes have after a task is given to someone else, or comes back.

use chrono::DateTime;
use mydrawers::{
    db::now,
    tasks::{
        inbox::{self, Kind},
        lists,
        model::{
            Actor, Field, Reminder, TaskUpdate,
            Visibility::{Private, Shared},
        },
        people, service,
        status::{self, Change},
    },
};

use crate::{
    common::family::Family,
    helpers::{add, assigned, dated, new_list, titled},
};

/// The ids of the reminders of a user, an hour before the task.
async fn reminders(family: &Family, actor: &Actor) -> Vec<String> {
    let moment = DateTime::parse_from_rfc3339("2099-01-05T17:00:00Z").unwrap();
    let inbox = inbox::read(family.db(), actor, None, &Kind::ALL, moment.timestamp()).await;
    let items = inbox.unwrap().items.into_iter();
    let reminders = items.filter(|item| item.kind == Kind::Reminder);
    reminders.map(|item| item.id).collect()
}

#[tokio::test]
async fn whoever_is_still_reminded_keeps_his_reminder() {
    let family = Family::new().await;
    let (db, ana, ion) = (family.db(), &family.owner, &family.member);
    people::set_timezone(db, ana, "UTC").await.unwrap();
    let list = new_list(&family, Shared, &[]).await.id;
    let dentist = TaskUpdate {
        reminder: Some(Reminder::Before(60)),
        ..dated("Dentist", "2099-01-05", Some("18:00"))
    };
    let id = add(&family, ana, &list, dentist).await;
    let update = async |version, update| {
        let updated = service::update(db, ana, &id, version, update).await;
        updated.unwrap();
    };
    let nobody = || TaskUpdate {
        clear: vec![Field::Assignee],
        ..TaskUpdate::default()
    };
    let first = reminders(&family, ana).await;
    assert_eq!(first.len(), 1);
    assert_eq!(reminders(&family, ion).await.len(), 1);

    update(1, assigned(TaskUpdate::default(), ana)).await;
    assert_eq!(reminders(&family, ana).await, first);
    assert!(reminders(&family, ion).await.is_empty());

    update(2, nobody()).await;
    assert_eq!(reminders(&family, ana).await, first);
    assert_eq!(reminders(&family, ion).await.len(), 1);

    update(3, assigned(TaskUpdate::default(), ana)).await;
    update(4, assigned(TaskUpdate::default(), ion)).await;
    assert!(reminders(&family, ana).await.is_empty());
    assert_eq!(reminders(&family, ion).await.len(), 1);
}

#[tokio::test]
async fn the_assignee_is_told_again_when_the_task_comes_back() {
    let family = Family::new().await;
    let (db, ana, ion) = (family.db(), &family.owner, &family.member);
    let list = new_list(&family, Private, &[]).await.id;
    lists::set_visibility(db, ana, &list, 1, Shared)
        .await
        .unwrap();
    let id = [add(&family, ana, &list, assigned(titled("Milk"), ion)).await];
    let told = async || {
        let inbox = inbox::read(db, ion, None, &Kind::ALL, now()).await.unwrap();
        let items = inbox.items.iter();
        items.filter(|item| item.kind == Kind::TaskAssigned).count()
    };
    let change = async |actor: &Actor, to| {
        let changed = status::change(db, actor, &id, to).await;
        changed.unwrap();
    };
    for (close, reopen) in [
        (Change::Trash, Change::Restore),
        (Change::Complete, Change::Reopen),
    ] {
        assert_eq!(told().await, 1);
        change(ana, close).await;
        assert_eq!(told().await, 0, "{close:?}");
        change(ana, reopen).await;
        assert_eq!(told().await, 1, "{reopen:?}");
    }
    // Not when he does it himself, nor while the task is done.
    change(ion, Change::Trash).await;
    change(ion, Change::Restore).await;
    assert_eq!(told().await, 0);
    for to in [Change::Complete, Change::Trash, Change::Restore] {
        change(ana, to).await;
    }
    assert_eq!(told().await, 0);
}

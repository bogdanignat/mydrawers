//! What the changes of lists and tasks put in the inboxes and take out of them. Always in the
//! transaction of the change.

use sqlx::SqliteConnection;

use super::{KEPT_SECONDS, Kind};
use crate::{
    db::now,
    repo::members,
    tasks::{
        Result,
        model::{Actor, List, Task},
        repository::inbox::{self, NewItem},
    },
};

/// Tells everyone but its owner.
pub async fn list_shared(tx: &mut SqliteConnection, actor: &Actor, list: &List) -> Result<()> {
    let now = now();
    inbox::delete_before(&mut *tx, now - KEPT_SECONDS).await?;
    let members = members::active_people(&mut *tx).await?;
    for member in members.iter().filter(|member| member.id != list.owner_id) {
        let item = NewItem {
            user_id: &member.id,
            kind: Kind::ListShared,
            list_id: &list.id,
            task_id: None,
            occurs_on: None,
            caused_by: Some(&actor.user.id),
            cause: &format!("list_shared:{}", list.id),
            visible_at: now,
        };
        inbox::insert(&mut *tx, &item, now).await?;
    }
    Ok(())
}

/// Also takes what is already confirmed, so that sharing the list again is announced again.
pub async fn list_unshared(tx: &mut SqliteConnection, list: &List) -> Result<()> {
    Ok(inbox::delete_of_others(tx, &list.id, &list.owner_id).await?)
}

/// Tells the assignee, unless he did it himself or the task is already done.
pub async fn task_assigned(tx: &mut SqliteConnection, actor: &Actor, task: &Task) -> Result<()> {
    let assignee = task.content.assigned_to.as_ref();
    let Some(user_id) = assignee.filter(|id| **id != actor.user.id) else {
        return Ok(());
    };
    if task.completed_at.is_some() {
        return Ok(());
    }
    let now = now();
    inbox::delete_before(&mut *tx, now - KEPT_SECONDS).await?;
    let item = NewItem {
        user_id,
        kind: Kind::TaskAssigned,
        list_id: &task.list_id,
        task_id: Some(&task.id),
        occurs_on: None,
        caused_by: Some(&actor.user.id),
        // With the version, because he can be assigned again after someone else.
        cause: &format!("task_assigned:{}:{}", task.id, task.version),
        visible_at: now,
    };
    Ok(inbox::insert(tx, &item, now).await?)
}

/// Reminders that are still valid come back when the inbox is read. Those of a task that only got
/// another assignee stay as they are for whoever is still reminded.
pub async fn task_updated(
    tx: &mut SqliteConnection,
    actor: &Actor,
    old: &Task,
    new: &Task,
    rescheduled: bool,
) -> Result<()> {
    let reassigned = old.content.assigned_to != new.content.assigned_to;
    if rescheduled {
        inbox::withdraw(&mut *tx, &new.id, Some(Kind::Reminder), None).await?;
    }
    if reassigned {
        if let Some(assignee) = &new.content.assigned_to {
            inbox::withdraw_reminders_of_others(&mut *tx, &new.id, assignee).await?;
        }
        inbox::withdraw(&mut *tx, &new.id, Some(Kind::TaskAssigned), None).await?;
        task_assigned(tx, actor, new).await?;
    }
    Ok(())
}

/// Done or deleted.
pub async fn task_closed(tx: &mut SqliteConnection, task_id: &str) -> Result<()> {
    Ok(inbox::withdraw(tx, task_id, None, None).await?)
}

/// One day of a repeating task was done or skipped.
pub async fn day_closed(tx: &mut SqliteConnection, task_id: &str, occurs_on: &str) -> Result<()> {
    let kind = Some(Kind::Reminder);
    Ok(inbox::withdraw(tx, task_id, kind, Some(occurs_on)).await?)
}

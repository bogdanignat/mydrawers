//! The only place that decides what an actor may do with a list.
//! Whoever sees a list may also add, change, complete, delete and restore its tasks.

use sqlx::{SqliteConnection, SqliteExecutor};

use super::{
    Error, Result,
    model::{Actor, List, Task, Visibility},
    repository::{lists, tasks},
};
use crate::repo::{members, users::Role};

#[derive(Debug, Clone, Copy)]
pub enum Operation {
    Rename,
    Share,
    Unshare,
    /// And back.
    Archive,
}

/// The list, archived or not, if the actor may see it.
pub async fn find_list(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> Result<List> {
    let list = lists::find(db, &actor.user.id, id).await?;
    list.ok_or(Error::ListNotFound)
}

/// The list, if tasks can be added to it.
pub async fn find_active_list(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    id: &str,
) -> Result<List> {
    let list = find_list(db, actor, id).await?;
    match list.archived_at {
        None => Ok(list),
        Some(_) => Err(ARCHIVED),
    }
}

/// The task, deleted or not, if it can be changed: everything in an archived list stays as it is.
pub async fn find_task(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> Result<Task> {
    let task = tasks::find(db, &actor.user.id, id).await?;
    let task = task.ok_or(Error::TaskNotFound)?;
    match task.list_archived {
        false => Ok(task),
        true => Err(ARCHIVED),
    }
}

const ARCHIVED: Error =
    Error::Invalid("The list is archived. Its tasks can be changed only after it is unarchived.");

/// `list` must come from one of the functions above.
pub fn check(actor: &Actor, list: &List, operation: Operation) -> Result<()> {
    use Operation::*;
    let owns = list.owner_id == actor.user.id;
    let allowed = match operation {
        Rename | Share => owns,
        // An admin sees only the lists of others that are shared.
        Unshare | Archive => owns || actor.user.role == Role::Admin,
    };
    allowed.then_some(()).ok_or(Error::Forbidden)
}

pub async fn check_assignee(db: &mut SqliteConnection, list: &List, user_id: &str) -> Result<()> {
    let sees_list = list.visibility == Visibility::Shared || list.owner_id == user_id;
    if sees_list && members::is_active(db, user_id).await? {
        return Ok(());
    }
    Err(Error::CannotBeAssigned)
}

/// The current version is told only to actors who can see `what`, so call this after the functions
/// above.
pub fn check_version(what: &'static str, current_version: i64, expected: i64) -> Result<()> {
    match current_version == expected {
        true => Ok(()),
        false => Err(Error::Conflict {
            what,
            current_version,
        }),
    }
}

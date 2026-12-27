//! Completing, deleting and restoring tasks, many at once. Nothing can be overwritten, so there is
//! no expected version, and a task that is already as asked stays as it is.

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Error, Result, access,
    inbox::events,
    input,
    model::{Actor, Task},
    repository::changes,
    service::{DELETED, check_limit},
};
use crate::actor::begin_write;

#[derive(Debug, Clone, Copy)]
pub enum Change {
    Complete,
    Reopen,
    Trash,
    Restore,
}

/// All or none.
pub async fn change(
    db: &SqlitePool,
    actor: &Actor,
    ids: &[String],
    change: Change,
) -> Result<Vec<Task>> {
    input::check_batch(ids.len())?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let mut tasks = Vec::with_capacity(ids.len());
    for (index, id) in ids.iter().enumerate() {
        let task = change_one(&mut tx, &actor, id, change).await;
        tasks.push(task.map_err(|error| error.at("ids", index))?);
    }
    tx.commit().await?;
    Ok(tasks)
}

async fn change_one(
    tx: &mut SqliteConnection,
    actor: &Actor,
    id: &str,
    change: Change,
) -> Result<Task> {
    let task = access::find_task(&mut *tx, actor, id).await?;
    let (done, deleted) = (task.completed_at.is_some(), task.deleted_at.is_some());
    match change {
        Change::Complete | Change::Reopen if deleted => return Err(DELETED),
        Change::Complete | Change::Reopen if task.content.schedule.repeat.is_some() => {
            return Err(Error::Repeats);
        }
        Change::Complete if !done => {
            changes::set_completed_by(&mut *tx, id, Some(&actor.user.id)).await?;
        }
        Change::Reopen if done => changes::set_completed_by(&mut *tx, id, None).await?,
        Change::Trash if !deleted => changes::set_deleted(&mut *tx, id, true).await?,
        Change::Restore if deleted => changes::set_deleted(&mut *tx, id, false).await?,
        _ => return Ok(task),
    }
    changes::bump_version(&mut *tx, id, actor).await?;
    let task = access::find_task(&mut *tx, actor, id).await?;
    match change {
        Change::Reopen | Change::Restore => {
            check_limit(&mut *tx, &task.list_id).await?;
            // Closing it took the announcement away.
            events::task_assigned(tx, actor, &task).await?;
        }
        Change::Complete | Change::Trash => events::task_closed(tx, id).await?,
    }
    Ok(task)
}

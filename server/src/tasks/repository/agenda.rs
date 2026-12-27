//! What the agenda reads. The days are on the calendar of each task, so the caller asks for a few
//! more than he shows.

use sqlx::SqliteExecutor;

use super::{tasks::select, visible};
use crate::tasks::model::{State, Task};

/// Which tasks belong in the agenda of the user `?1`; `?2` adds those assigned to others.
macro_rules! in_agenda {
    () => {
        concat!(
            visible!(),
            " AND task_lists.archived_at IS NULL AND tasks.deleted_at IS NULL
              AND (?2 OR task_lists.visibility = 'private' OR tasks.assigned_to IS NULL
                   OR tasks.assigned_to = ?1)"
        )
    };
}

/// The tasks that can come between two days, both included.
pub async fn tasks(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    include_others: bool,
    (from, to): (&str, &str),
) -> sqlx::Result<Vec<Task>> {
    sqlx::query_as(concat!(
        select!(),
        " WHERE ",
        in_agenda!(),
        " AND tasks.due_on <= ?4
          AND CASE WHEN tasks.repeat_every IS NULL THEN tasks.due_on >= ?3
                   ELSE tasks.repeat_until IS NULL OR tasks.repeat_until >= ?3 END"
    ))
    .bind(user_id)
    .bind(include_others)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// The open tasks that do not repeat, with a date up to `to`.
pub async fn unfinished(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    include_others: bool,
    to: &str,
) -> sqlx::Result<Vec<Task>> {
    sqlx::query_as(concat!(
        select!(),
        " WHERE ",
        in_agenda!(),
        " AND tasks.due_on <= ?3 AND tasks.repeat_every IS NULL AND tasks.completed_at IS NULL"
    ))
    .bind(user_id)
    .bind(include_others)
    .bind(to)
    .fetch_all(db)
    .await
}

/// The task, the day and the state of everything marked between two days, both included.
pub async fn marks(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    include_others: bool,
    (from, to): (&str, &str),
) -> sqlx::Result<Vec<(String, String, State)>> {
    sqlx::query_as(concat!(
        "SELECT task_occurrences.task_id, task_occurrences.occurs_on, task_occurrences.state
         FROM task_occurrences JOIN tasks ON tasks.id = task_occurrences.task_id
              JOIN task_lists ON task_lists.id = tasks.list_id
         WHERE ",
        in_agenda!(),
        " AND task_occurrences.occurs_on BETWEEN ?3 AND ?4"
    ))
    .bind(user_id)
    .bind(include_others)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

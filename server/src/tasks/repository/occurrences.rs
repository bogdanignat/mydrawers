//! The days of repeating tasks that were done or skipped.

use sqlx::SqliteExecutor;

use crate::{db::now, tasks::model::State};

/// Keeps who marked it first if it already has this state.
pub async fn save(
    db: impl SqliteExecutor<'_>,
    task_id: &str,
    occurs_on: &str,
    state: State,
    user_id: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO task_occurrences (task_id, occurs_on, state, marked_by, marked_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (task_id, occurs_on) DO UPDATE
         SET state = excluded.state, marked_by = excluded.marked_by, marked_at = excluded.marked_at
         WHERE state <> excluded.state",
    )
    .bind(task_id)
    .bind(occurs_on)
    .bind(state)
    .bind(user_id)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn delete(
    db: impl SqliteExecutor<'_>,
    task_id: &str,
    occurs_on: &str,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM task_occurrences WHERE task_id = ? AND occurs_on = ?")
        .bind(task_id)
        .bind(occurs_on)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn delete_all(db: impl SqliteExecutor<'_>, task_id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM task_occurrences WHERE task_id = ?")
        .bind(task_id)
        .execute(db)
        .await?;
    Ok(())
}

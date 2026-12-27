//! Writing tasks.

use sqlx::SqliteExecutor;
use uuid::Uuid;

use crate::{
    db::now,
    tasks::model::{Actor, Content, List},
};

/// Version 1 of a task. Returns its id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    list_id: &str,
    content: &Content,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO tasks
             (id, list_id, title, details, due_on, due_time, timezone, duration_minutes,
              assigned_to, version, last_actor_type, last_actor_id, last_actor_label, created_at,
              updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, ?10, ?11, ?12, ?13, ?13)",
    )
    .bind(&id)
    .bind(list_id)
    .bind(&content.title)
    .bind(&content.details)
    .bind(&content.schedule.due_on)
    .bind(&content.schedule.due_time)
    .bind(&content.schedule.timezone)
    .bind(content.schedule.duration_minutes)
    .bind(&content.assigned_to)
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
}

/// Records a change made by the functions below.
pub async fn bump_version(
    db: impl SqliteExecutor<'_>,
    id: &str,
    actor: &Actor,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE tasks SET version = version + 1, updated_at = ?, last_actor_type = ?,
             last_actor_id = ?, last_actor_label = ?
         WHERE id = ?",
    )
    .bind(now())
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn set_content(
    db: impl SqliteExecutor<'_>,
    id: &str,
    content: &Content,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE tasks SET title = ?, details = ?, due_on = ?, due_time = ?, timezone = ?,
             duration_minutes = ?, assigned_to = ?
         WHERE id = ?",
    )
    .bind(&content.title)
    .bind(&content.details)
    .bind(&content.schedule.due_on)
    .bind(&content.schedule.due_time)
    .bind(&content.schedule.timezone)
    .bind(content.schedule.duration_minutes)
    .bind(&content.assigned_to)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// Completes the task, or opens it again if nobody completed it.
pub async fn set_completed_by(
    db: impl SqliteExecutor<'_>,
    id: &str,
    user_id: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE tasks SET completed_at = ?, completed_by = ? WHERE id = ?")
        .bind(user_id.map(|_| now()))
        .bind(user_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn set_deleted(db: impl SqliteExecutor<'_>, id: &str, deleted: bool) -> sqlx::Result<()> {
    sqlx::query("UPDATE tasks SET deleted_at = ? WHERE id = ?")
        .bind(deleted.then(now))
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Leaves only the owner of the list as an assignee, also of the done and deleted tasks.
pub async fn unassign_others(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    list: &List,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE tasks SET assigned_to = NULL, version = version + 1, updated_at = ?,
             last_actor_type = ?, last_actor_id = ?, last_actor_label = ?
         WHERE list_id = ? AND assigned_to <> ?",
    )
    .bind(now())
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(&list.id)
    .bind(&list.owner_id)
    .execute(db)
    .await?;
    Ok(())
}

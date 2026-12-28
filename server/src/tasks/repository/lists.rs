use sqlx::SqliteExecutor;
use uuid::Uuid;

use super::visible;
use crate::{
    db::now,
    tasks::model::{Actor, List, ListKind, Visibility},
};

/// The columns of `List`.
macro_rules! columns {
    () => {
        "task_lists.id, task_lists.owner_id,
         (SELECT name FROM users WHERE users.id = task_lists.owner_id) AS owner_name,
         task_lists.name, task_lists.kind, task_lists.visibility, task_lists.version,
         task_lists.last_actor_type AS actor_type, task_lists.last_actor_id AS actor_id,
         task_lists.last_actor_label AS actor_label,
         coalesce((SELECT name FROM users WHERE users.id = task_lists.last_actor_id), '')
             AS last_actor_name,
         task_lists.archived_at,
         (SELECT COUNT(*) FROM tasks
          WHERE list_id = task_lists.id AND completed_at IS NULL AND deleted_at IS NULL)
             AS open_tasks,
         (SELECT COUNT(*) FROM tasks WHERE list_id = task_lists.id AND deleted_at IS NULL)
             AS total_tasks,
         task_lists.created_at, task_lists.updated_at"
    };
}

pub async fn find(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
) -> sqlx::Result<Option<List>> {
    sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM task_lists WHERE task_lists.id = ?2 AND ",
        visible!()
    ))
    .bind(user_id)
    .bind(id)
    .fetch_optional(db)
    .await
}

/// The oldest first.
pub async fn visible(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    with_archived: bool,
) -> sqlx::Result<Vec<List>> {
    sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM task_lists WHERE (?2 OR task_lists.archived_at IS NULL) AND ",
        visible!(),
        " ORDER BY task_lists.id"
    ))
    .bind(user_id)
    .bind(with_archived)
    .fetch_all(db)
    .await
}

/// Version 1 of a list owned by the actor. Returns its id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    name: &str,
    visibility: Visibility,
    kind: ListKind,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO task_lists
             (id, owner_id, name, visibility, kind, version, last_actor_type, last_actor_id,
              last_actor_label, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?2, ?7, ?8, ?8)",
    )
    .bind(&id)
    .bind(&actor.user.id)
    .bind(name)
    .bind(visibility)
    .bind(kind)
    .bind(actor.kind)
    .bind(&actor.label)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
}

/// Writes what can be changed in a list as its next version, which it returns.
pub async fn save(db: impl SqliteExecutor<'_>, actor: &Actor, list: &List) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "UPDATE task_lists SET name = ?, kind = ?, visibility = ?, archived_at = ?,
             version = version + 1, updated_at = ?, last_actor_type = ?, last_actor_id = ?,
             last_actor_label = ?
         WHERE id = ? RETURNING version",
    )
    .bind(&list.name)
    .bind(list.kind)
    .bind(list.visibility)
    .bind(list.archived_at)
    .bind(now())
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(&list.id)
    .fetch_one(db)
    .await
}

pub async fn count_active(db: impl SqliteExecutor<'_>, owner_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM task_lists WHERE owner_id = ? AND archived_at IS NULL")
        .bind(owner_id)
        .fetch_one(db)
        .await
}

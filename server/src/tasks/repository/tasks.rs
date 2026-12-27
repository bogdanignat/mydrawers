//! Reading tasks.

use sqlx::SqliteExecutor;

use super::visible;
use crate::{
    notes::cursor::Cursor,
    tasks::{
        model::{Task, TaskFilter},
        schedule::Schedule,
    },
};

/// The columns of `Task`, and where they come from.
macro_rules! select {
    () => {
        "SELECT tasks.id, tasks.list_id, task_lists.name AS list_name,
                task_lists.visibility AS list_visibility,
                task_lists.archived_at IS NOT NULL AS list_archived, tasks.title, tasks.details,
                tasks.due_on, tasks.due_time, tasks.timezone, tasks.duration_minutes,
                tasks.repeat_every, tasks.repeat_weekdays, tasks.repeat_until,
                tasks.reminder_minutes, tasks.reminder_time,
                tasks.assigned_to,
                (SELECT name FROM users WHERE users.id = tasks.assigned_to) AS assignee_name,
                tasks.completed_at,
                (SELECT name FROM users WHERE users.id = tasks.completed_by) AS completed_by_name,
                tasks.version, tasks.last_actor_type AS actor_type,
                tasks.last_actor_id AS actor_id, tasks.last_actor_label AS actor_label,
                coalesce((SELECT name FROM users WHERE users.id = tasks.last_actor_id), '')
                    AS last_actor_name,
                tasks.deleted_at, tasks.created_at, tasks.updated_at
         FROM tasks JOIN task_lists ON task_lists.id = tasks.list_id"
    };
}

pub(super) use select;

pub async fn find(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
) -> sqlx::Result<Option<Task>> {
    sqlx::query_as(concat!(select!(), " WHERE tasks.id = ?2 AND ", visible!()))
        .bind(user_id)
        .bind(id)
        .fetch_optional(db)
        .await
}

/// The last changed first, after `cursor`.
pub async fn page(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    filter: &TaskFilter,
    cursor: Option<&Cursor>,
    limit: u32,
) -> sqlx::Result<Vec<Task>> {
    sqlx::query_as(concat!(
        select!(),
        " WHERE ",
        visible!(),
        " AND CASE WHEN ?2 IS NULL THEN task_lists.archived_at IS NULL ELSE tasks.list_id = ?2 END
          AND (tasks.deleted_at IS NOT NULL) = (?3 = 'trashed')
          AND CASE ?3 WHEN 'open' THEN tasks.completed_at IS NULL
                      WHEN 'done' THEN tasks.completed_at IS NOT NULL
                      ELSE 1 END
          AND (NOT ?4 OR tasks.assigned_to = ?1)
          AND (?5 IS NULL OR tasks.due_on >= ?5)
          AND (?6 IS NULL OR tasks.due_on <= ?6)
          AND (?7 IS NULL OR (tasks.updated_at, tasks.id) < (?7, ?8))
          ORDER BY tasks.updated_at DESC, tasks.id DESC LIMIT ?9"
    ))
    .bind(user_id)
    .bind(&filter.list_id)
    .bind(filter.status)
    .bind(filter.assigned_to_me)
    .bind(&filter.due_from)
    .bind(&filter.due_to)
    .bind(cursor.map(|cursor| cursor.updated_at))
    .bind(cursor.map(|cursor| &cursor.id))
    .bind(limit)
    .fetch_all(db)
    .await
}

/// The ids, titles and schedules of the open tasks.
pub async fn open_schedules(
    db: impl SqliteExecutor<'_>,
    list_id: &str,
) -> sqlx::Result<Vec<Scheduled>> {
    sqlx::query_as(
        "SELECT id, title, due_on, due_time, timezone, duration_minutes, repeat_every,
                repeat_weekdays, repeat_until, reminder_minutes, reminder_time
         FROM tasks WHERE list_id = ? AND completed_at IS NULL AND deleted_at IS NULL",
    )
    .bind(list_id)
    .fetch_all(db)
    .await
}

#[derive(sqlx::FromRow)]
pub struct Scheduled {
    pub id: String,
    pub title: String,
    #[sqlx(flatten)]
    pub schedule: Schedule,
}

pub async fn count_open(db: impl SqliteExecutor<'_>, list_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM tasks
         WHERE list_id = ? AND completed_at IS NULL AND deleted_at IS NULL",
    )
    .bind(list_id)
    .fetch_one(db)
    .await
}

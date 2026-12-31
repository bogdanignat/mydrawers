//! What the users have to be told.

use serde_json::json;
use sqlx::SqliteExecutor;
use uuid::Uuid;

use super::visible;
use crate::{
    repo::event_subscriptions::Subscription,
    tasks::{inbox::Kind, schedule::Schedule},
};

pub struct NewItem<'a> {
    pub user_id: &'a str,
    pub kind: Kind,
    pub list_id: &'a str,
    pub task_id: Option<&'a str>,
    pub occurs_on: Option<&'a str>,
    pub caused_by: Option<&'a str>,
    /// Two items of a user never have the same one.
    pub cause: &'a str,
    pub visible_at: i64,
}

/// Does nothing if the user already has it, or if that day of the task was done or skipped.
pub async fn insert(db: impl SqliteExecutor<'_>, item: &NewItem<'_>, now: i64) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO inbox_items (id, user_id, kind, list_id, task_id, occurs_on, caused_by, cause,
                                  visible_at, created_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10
         WHERE NOT EXISTS (SELECT 1 FROM task_occurrences WHERE task_id = ?5 AND occurs_on = ?6)
         ON CONFLICT (user_id, cause) DO NOTHING",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(item.user_id)
    .bind(item.kind)
    .bind(item.list_id)
    .bind(item.task_id)
    .bind(item.occurs_on)
    .bind(item.caused_by)
    .bind(item.cause)
    .bind(item.visible_at)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
pub struct Row {
    pub id: String,
    pub kind: Kind,
    pub visible_at: i64,
    pub list_id: String,
    pub list_name: String,
    pub task_id: Option<String>,
    pub title: Option<String>,
    pub occurs_on: Option<String>,
    pub caused_by_name: Option<String>,
    /// Empty without a task.
    #[sqlx(flatten)]
    pub schedule: Schedule,
}

/// What the user `?1` has not confirmed until the moment `?2`, only about what he can still see.
macro_rules! open {
    () => {
        concat!(
            " FROM inbox_items JOIN task_lists ON task_lists.id = inbox_items.list_id
                  LEFT JOIN tasks ON tasks.id = inbox_items.task_id
             WHERE inbox_items.user_id = ?1 AND inbox_items.acknowledged_at IS NULL
                   AND inbox_items.visible_at <= ?2 AND task_lists.archived_at IS NULL
                   AND tasks.deleted_at IS NULL AND ",
            visible!()
        )
    };
}

/// For `json_each`.
fn names(kinds: &[Kind]) -> String {
    let names: Vec<_> = kinds.iter().map(|kind| kind.as_str()).collect();
    json!(names).to_string()
}

/// Only of these kinds, the newest first. With `id`, at most that one.
pub async fn unacknowledged(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: Option<&str>,
    kinds: &[Kind],
    now: i64,
    limit: u32,
) -> sqlx::Result<Vec<Row>> {
    sqlx::query_as(concat!(
        "SELECT inbox_items.id, inbox_items.kind, inbox_items.visible_at, inbox_items.list_id,
                task_lists.name AS list_name, inbox_items.task_id, tasks.title,
                inbox_items.occurs_on,
                (SELECT name FROM users WHERE users.id = inbox_items.caused_by) AS caused_by_name,
                tasks.due_on, tasks.due_time, tasks.timezone, tasks.duration_minutes,
                tasks.repeat_every, tasks.repeat_weekdays, tasks.repeat_until,
                tasks.reminder_minutes, tasks.reminder_time",
        open!(),
        " AND (?3 IS NULL OR inbox_items.id = ?3)
              AND inbox_items.kind IN (SELECT value FROM json_each(?5))
          ORDER BY inbox_items.visible_at DESC, inbox_items.id DESC LIMIT ?4"
    ))
    .bind(user_id)
    .bind(now)
    .bind(id)
    .bind(limit)
    .bind(names(kinds))
    .fetch_all(db)
    .await
}

/// An item without anything that others have written.
#[derive(Debug, sqlx::FromRow)]
pub struct Notice {
    pub id: String,
    pub kind: Kind,
    pub visible_at: i64,
}

/// The unconfirmed items of these kinds that came after the subscription and have no delivery for it
/// yet.
pub async fn unsent(
    db: impl SqliteExecutor<'_>,
    subscription: &Subscription,
    kinds: &[Kind],
    now: i64,
) -> sqlx::Result<Vec<Notice>> {
    sqlx::query_as(concat!(
        "SELECT inbox_items.id, inbox_items.kind, inbox_items.visible_at",
        open!(),
        " AND inbox_items.id > ?3 AND inbox_items.visible_at >= ?4
              AND NOT EXISTS (SELECT 1 FROM event_deliveries
                              WHERE subscription_id = ?5 AND item_id = inbox_items.id)
              AND inbox_items.kind IN (SELECT value FROM json_each(?6))
          ORDER BY inbox_items.id"
    ))
    .bind(&subscription.user_id)
    .bind(now)
    .bind(&subscription.after_item)
    .bind(subscription.created_at)
    .bind(&subscription.id)
    .bind(names(kinds))
    .fetch_all(db)
    .await
}

/// `None` if there is no longer a reason to tell the user.
pub async fn find_open(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    kinds: &[Kind],
    now: i64,
    id: &str,
) -> sqlx::Result<Option<Notice>> {
    sqlx::query_as(concat!(
        "SELECT inbox_items.id, inbox_items.kind, inbox_items.visible_at",
        open!(),
        " AND inbox_items.id = ?3
              AND inbox_items.kind IN (SELECT value FROM json_each(?4))"
    ))
    .bind(user_id)
    .bind(now)
    .bind(id)
    .bind(names(kinds))
    .fetch_optional(db)
    .await
}

/// `false` if the user has no such item of these kinds.
pub async fn acknowledge(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
    kinds: &[Kind],
    now: i64,
) -> sqlx::Result<bool> {
    let changed = sqlx::query(
        "UPDATE inbox_items SET acknowledged_at = coalesce(acknowledged_at, ?)
         WHERE id = ? AND user_id = ? AND kind IN (SELECT value FROM json_each(?))",
    )
    .bind(now)
    .bind(id)
    .bind(user_id)
    .bind(names(kinds))
    .execute(db)
    .await?;
    Ok(changed.rows_affected() == 1)
}

/// Takes back what is not confirmed yet about a task: of one kind or of all, about one day or all.
pub async fn withdraw(
    db: impl SqliteExecutor<'_>,
    task_id: &str,
    kind: Option<Kind>,
    occurs_on: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM inbox_items WHERE task_id = ?1 AND acknowledged_at IS NULL
             AND (?2 IS NULL OR kind = ?2) AND (?3 IS NULL OR occurs_on = ?3)",
    )
    .bind(task_id)
    .bind(kind)
    .bind(occurs_on)
    .execute(db)
    .await?;
    Ok(())
}

/// Leaves the reminders of a task only to its assignee, except for those already confirmed.
pub async fn withdraw_reminders_of_others(
    db: impl SqliteExecutor<'_>,
    task_id: &str,
    assignee: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM inbox_items WHERE task_id = ? AND kind = 'reminder' AND user_id <> ?
             AND acknowledged_at IS NULL",
    )
    .bind(task_id)
    .bind(assignee)
    .execute(db)
    .await?;
    Ok(())
}

/// Everything about a list, except for its owner.
pub async fn delete_of_others(
    db: impl SqliteExecutor<'_>,
    list_id: &str,
    owner_id: &str,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM inbox_items WHERE list_id = ? AND user_id <> ?")
        .bind(list_id)
        .bind(owner_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn delete_before(db: impl SqliteExecutor<'_>, moment: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM inbox_items WHERE visible_at < ?")
        .bind(moment)
        .execute(db)
        .await?;
    Ok(())
}

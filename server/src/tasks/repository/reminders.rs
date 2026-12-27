//! Which tasks may need a reminder, and for whom.

use sqlx::SqliteExecutor;

use crate::tasks::schedule::Schedule;

/// A task and one of the users to remind.
#[derive(sqlx::FromRow)]
pub struct Candidate {
    pub user_id: String,
    pub task_id: String,
    pub list_id: String,
    pub reminder_since: i64,
    #[sqlx(flatten)]
    pub schedule: Schedule,
}

/// The open tasks with a reminder that can come between two days, both included, for one user or
/// for all. The reminder is for the assignee, otherwise for everyone who sees the task.
pub async fn candidates(
    db: impl SqliteExecutor<'_>,
    user_id: Option<&str>,
    (from, to): (&str, &str),
) -> sqlx::Result<Vec<Candidate>> {
    sqlx::query_as(
        "SELECT users.id AS user_id, tasks.id AS task_id, tasks.list_id, tasks.reminder_since,
                tasks.due_on, tasks.due_time, tasks.timezone, tasks.duration_minutes,
                tasks.repeat_every, tasks.repeat_weekdays, tasks.repeat_until,
                tasks.reminder_minutes, tasks.reminder_time
         FROM tasks JOIN task_lists ON task_lists.id = tasks.list_id
              JOIN users ON (task_lists.visibility = 'shared' OR users.id = task_lists.owner_id)
                         AND (tasks.assigned_to IS NULL OR users.id = tasks.assigned_to)
         WHERE tasks.reminder_since IS NOT NULL AND tasks.completed_at IS NULL
               AND tasks.deleted_at IS NULL AND task_lists.archived_at IS NULL
               AND users.disabled_at IS NULL AND (?1 IS NULL OR users.id = ?1)
               AND tasks.due_on <= ?3
               AND CASE WHEN tasks.repeat_every IS NULL THEN tasks.due_on >= ?2
                        ELSE tasks.repeat_until IS NULL OR tasks.repeat_until >= ?2 END",
    )
    .bind(user_id)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

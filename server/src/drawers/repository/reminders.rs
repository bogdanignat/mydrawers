//! The dates of items in the inboxes of those who see their drawers.

use sqlx::SqliteExecutor;
use uuid::Uuid;

use super::visible;
use crate::{
    drawers::model::DueItem, repo::event_subscriptions::Subscription, tasks::inbox::Notice,
};

/// Names the reminder that an item has now. With another date or number of days it is another one.
macro_rules! cause {
    () => {
        "'drawer_due:' || drawer_items.id || ':' || drawer_items.due_on || ':'
             || drawer_items.remind_days_before"
    };
}

/// An item with a reminder and one of the users to tell.
#[derive(sqlx::FromRow)]
pub struct Candidate {
    pub user_id: String,
    pub timezone: Option<String>,
    pub drawer_id: String,
    pub item_id: String,
    pub due_on: String,
    pub remind_days_before: i64,
    pub remind_since: i64,
    pub cause: String,
}

/// The items due between two days, both included, for one user or for everyone who sees them.
pub async fn candidates(
    db: impl SqliteExecutor<'_>,
    user_id: Option<&str>,
    (from, to): (&str, &str),
) -> sqlx::Result<Vec<Candidate>> {
    sqlx::query_as(concat!(
        "SELECT users.id AS user_id, users.timezone, drawer_items.drawer_id,
                drawer_items.id AS item_id, drawer_items.due_on, drawer_items.remind_days_before,
                drawer_items.remind_since, ",
        cause!(),
        " AS cause
         FROM drawer_items JOIN drawers ON drawers.id = drawer_items.drawer_id JOIN users ON ",
        visible!("users.id"),
        " WHERE drawer_items.remind_days_before IS NOT NULL AND drawer_items.trashed_at IS NULL
            AND drawer_items.due_on BETWEEN ?2 AND ?3
            AND users.disabled_at IS NULL AND (?1 IS NULL OR users.id = ?1)"
    ))
    .bind(user_id)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// Does nothing if the user already has it.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    candidate: &Candidate,
    visible_at: i64,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO inbox_items (id, user_id, kind, drawer_id, drawer_item_id, occurs_on, cause,
                                  visible_at, created_at)
         VALUES (?, ?, 'drawer_due', ?, ?, ?, ?, ?, ?)
         ON CONFLICT (user_id, cause) DO NOTHING",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(&candidate.user_id)
    .bind(&candidate.drawer_id)
    .bind(&candidate.item_id)
    .bind(&candidate.due_on)
    .bind(&candidate.cause)
    .bind(visible_at)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// What the user `?1` has not confirmed until the moment `?2`, only about items that he can still see
/// and that still have the same reminder.
macro_rules! open {
    () => {
        concat!(
            " FROM inbox_items JOIN drawer_items ON drawer_items.id = inbox_items.drawer_item_id
                  JOIN drawers ON drawers.id = drawer_items.drawer_id
             WHERE inbox_items.user_id = ?1 AND inbox_items.acknowledged_at IS NULL
                   AND inbox_items.visible_at <= ?2 AND drawer_items.trashed_at IS NULL
                   AND inbox_items.cause = ",
            cause!(),
            " AND ",
            visible!()
        )
    };
}

#[derive(sqlx::FromRow)]
pub struct Row {
    /// Of the inbox item.
    pub id: String,
    pub visible_at: i64,
    #[sqlx(flatten)]
    pub item: DueItem,
}

/// The newest first. With `id`, at most that one.
pub async fn unacknowledged(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: Option<&str>,
    now: i64,
    limit: u32,
) -> sqlx::Result<Vec<Row>> {
    sqlx::query_as(concat!(
        "SELECT inbox_items.id, inbox_items.visible_at, drawer_items.drawer_id,
                drawers.name AS drawer_name, drawer_items.id AS item_id, drawer_items.title,
                drawer_items.due_on, drawers.view_spec ->> 'due_label' AS due_label",
        open!(),
        " AND (?3 IS NULL OR inbox_items.id = ?3)
          ORDER BY inbox_items.visible_at DESC, inbox_items.id DESC LIMIT ?4"
    ))
    .bind(user_id)
    .bind(now)
    .bind(id)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// The unconfirmed items that came after the subscription and have no delivery for it yet.
pub async fn unsent(
    db: impl SqliteExecutor<'_>,
    subscription: &Subscription,
    now: i64,
) -> sqlx::Result<Vec<Notice>> {
    sqlx::query_as(concat!(
        "SELECT inbox_items.id, inbox_items.kind, inbox_items.visible_at",
        open!(),
        " AND inbox_items.id > ?3 AND inbox_items.visible_at >= ?4
              AND NOT EXISTS (SELECT 1 FROM event_deliveries
                              WHERE subscription_id = ?5 AND item_id = inbox_items.id)
          ORDER BY inbox_items.id"
    ))
    .bind(&subscription.user_id)
    .bind(now)
    .bind(&subscription.after_item)
    .bind(subscription.created_at)
    .bind(&subscription.id)
    .fetch_all(db)
    .await
}

/// `None` if there is no longer a reason to tell the user.
pub async fn find_open(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    now: i64,
    id: &str,
) -> sqlx::Result<Option<Notice>> {
    sqlx::query_as(concat!(
        "SELECT inbox_items.id, inbox_items.kind, inbox_items.visible_at",
        open!(),
        " AND inbox_items.id = ?3"
    ))
    .bind(user_id)
    .bind(now)
    .bind(id)
    .fetch_optional(db)
    .await
}

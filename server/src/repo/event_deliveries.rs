//! Which inbox items were sent for which subscription, and which still have to be.

use sqlx::SqliteExecutor;

#[derive(Debug, sqlx::FromRow)]
pub struct Delivery {
    pub subscription_id: String,
    pub item_id: String,
}

/// Does nothing if the item was already added, even if it was sent since then.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    subscription_id: &str,
    item_id: &str,
    now: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO event_deliveries (subscription_id, item_id, next_attempt_at) VALUES (?, ?, ?)
         ON CONFLICT (subscription_id, item_id) DO NOTHING",
    )
    .bind(subscription_id)
    .bind(item_id)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// Those that have waited the longest, only one for each address.
pub async fn due(db: impl SqliteExecutor<'_>, now: i64, limit: u32) -> sqlx::Result<Vec<Delivery>> {
    // With MIN, SQLite takes the other columns from the row that has it.
    sqlx::query_as(
        "SELECT subscription_id, item_id, MIN(next_attempt_at) AS waiting_since
         FROM event_deliveries
              JOIN event_subscriptions ON event_subscriptions.id = subscription_id
         WHERE next_attempt_at <= ?
         GROUP BY event_subscriptions.url ORDER BY waiting_since LIMIT ?",
    )
    .bind(now)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// How many attempts there were, or `None` if it is no longer time for another one.
pub async fn attempts_if_due(
    db: impl SqliteExecutor<'_>,
    delivery: &Delivery,
    now: i64,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT attempts FROM event_deliveries
         WHERE subscription_id = ? AND item_id = ? AND next_attempt_at <= ?",
    )
    .bind(&delivery.subscription_id)
    .bind(&delivery.item_id)
    .bind(now)
    .fetch_optional(db)
    .await
}

/// Without `next` there will be no other attempt.
pub async fn count_attempt(
    db: impl SqliteExecutor<'_>,
    delivery: &Delivery,
    next: Option<i64>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE event_deliveries SET attempts = attempts + 1, next_attempt_at = ?
         WHERE subscription_id = ? AND item_id = ?",
    )
    .bind(next)
    .bind(&delivery.subscription_id)
    .bind(&delivery.item_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Received or given up.
pub async fn finish(db: impl SqliteExecutor<'_>, delivery: &Delivery) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE event_deliveries SET next_attempt_at = NULL
         WHERE subscription_id = ? AND item_id = ?",
    )
    .bind(&delivery.subscription_id)
    .bind(&delivery.item_id)
    .execute(db)
    .await?;
    Ok(())
}

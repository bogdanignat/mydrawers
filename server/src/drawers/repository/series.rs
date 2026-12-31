use serde_json::json;
use sqlx::SqliteExecutor;
use uuid::Uuid;

use crate::drawers::values::model::{KnownSeries, Series};

/// Those of a drawer that have values on items outside the trash, the oldest first.
pub async fn visible(db: impl SqliteExecutor<'_>, drawer_id: &str) -> sqlx::Result<Vec<Series>> {
    sqlx::query_as(
        "WITH active AS (
             SELECT drawer_values.series_id, drawer_values.measured_at, drawer_values.value,
                    drawer_values.low, drawer_values.high,
                    ROW_NUMBER() OVER (PARTITION BY drawer_values.series_id
                                       ORDER BY drawer_values.measured_at DESC,
                                                drawer_values.id DESC) AS place
             FROM drawer_values JOIN drawer_items ON drawer_items.id = drawer_values.item_id
             WHERE drawer_items.drawer_id = ?1 AND drawer_items.trashed_at IS NULL)
         SELECT drawer_series.key, drawer_series.label, drawer_series.unit,
                COUNT(*) AS value_count, MIN(active.measured_at) AS first_at,
                MAX(active.measured_at) AS last_at,
                MAX(active.value) FILTER (WHERE active.place = 1) AS last_value,
                MAX(active.low) FILTER (WHERE active.place = 1) AS last_low,
                MAX(active.high) FILTER (WHERE active.place = 1) AS last_high
         FROM drawer_series JOIN active ON active.series_id = drawer_series.id
         WHERE drawer_series.drawer_id = ?1
         GROUP BY drawer_series.id ORDER BY drawer_series.id",
    )
    .bind(drawer_id)
    .fetch_all(db)
    .await
}

/// Whether `visible` has all these keys.
pub async fn are_visible(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    keys: &[String],
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT NOT EXISTS (
             SELECT 1 FROM json_each(?2) AS wanted
             WHERE NOT EXISTS (
                 SELECT 1 FROM drawer_series
                 JOIN drawer_values ON drawer_values.series_id = drawer_series.id
                 JOIN drawer_items ON drawer_items.id = drawer_values.item_id
                 WHERE drawer_series.drawer_id = ?1 AND drawer_series.key = wanted.value
                   AND drawer_items.trashed_at IS NULL))",
    )
    .bind(drawer_id)
    .bind(json!(keys).to_string())
    .fetch_one(db)
    .await
}

/// Also those that only the items in the trash have.
pub async fn all(db: impl SqliteExecutor<'_>, drawer_id: &str) -> sqlx::Result<Vec<KnownSeries>> {
    sqlx::query_as("SELECT id, key, unit FROM drawer_series WHERE drawer_id = ?")
        .bind(drawer_id)
        .fetch_all(db)
        .await
}

/// Returns its id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    key: &str,
    label: &str,
    unit: &str,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO drawer_series (id, drawer_id, key, label, unit) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(drawer_id)
    .bind(key)
    .bind(label)
    .bind(unit)
    .execute(db)
    .await?;
    Ok(id)
}

/// Deletes those without any value, not even in the trash.
pub async fn delete_empty(db: impl SqliteExecutor<'_>, drawer_id: &str) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM drawer_series
         WHERE drawer_id = ?
           AND NOT EXISTS (SELECT 1 FROM drawer_values WHERE series_id = drawer_series.id)",
    )
    .bind(drawer_id)
    .execute(db)
    .await?;
    Ok(())
}

use serde_json::json;
use sqlx::SqliteExecutor;
use uuid::Uuid;

use crate::drawers::values::model::{NewValue, NewestValue, Value, ValueFilter};

/// The columns of `Value`, in a drawer that the user can see, which the caller has checked, without the
/// items in the trash: of these series, if given, and of this item, if given. `more` adds columns.
macro_rules! select {
    () => {
        select!("")
    };
    ($more:literal) => {
        concat!(
            "SELECT drawer_values.id, drawer_values.item_id, drawer_items.title AS item_title,
                drawer_series.key, drawer_series.label, drawer_series.unit,
                drawer_values.measured_at, drawer_values.value, drawer_values.low,
                drawer_values.high, drawer_values.note",
            $more,
            " FROM drawer_series
         JOIN drawer_values ON drawer_values.series_id = drawer_series.id
         JOIN drawer_items ON drawer_items.id = drawer_values.item_id
         WHERE drawer_series.drawer_id = ?1 AND drawer_items.trashed_at IS NULL
           AND (?2 IS NULL OR drawer_series.key IN (SELECT value FROM json_each(?2)))
           AND (?3 IS NULL OR drawer_values.item_id = ?3)"
        )
    };
}

/// The oldest first, after the cursor. The times in the filter are compared as they are.
pub async fn matching(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    filter: &ValueFilter,
    limit: u32,
) -> sqlx::Result<Vec<Value>> {
    let keys = (!filter.keys.is_empty()).then(|| json!(filter.keys).to_string());
    let cursor = filter.cursor.as_ref();
    sqlx::query_as(concat!(
        select!(),
        " AND (?4 IS NULL OR drawer_values.measured_at >= ?4)
          AND (?5 IS NULL OR drawer_values.measured_at <= ?5)
          AND (?6 IS NULL OR (drawer_values.measured_at, drawer_values.id) > (?6, ?7))
          ORDER BY drawer_values.measured_at, drawer_values.id LIMIT ?8"
    ))
    .bind(drawer_id)
    .bind(keys)
    .bind(&filter.item_id)
    .bind(&filter.from)
    .bind(&filter.to)
    .bind(cursor.map(|cursor| &cursor.measured_at))
    .bind(cursor.map(|cursor| &cursor.id))
    .bind(limit)
    .fetch_all(db)
    .await
}

/// The newest first, from the series with this key. `from` and `to` are compared as they are.
pub async fn latest(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    key: &str,
    item_id: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
    limit: u32,
) -> sqlx::Result<Vec<Value>> {
    sqlx::query_as(concat!(
        select!(),
        " AND (?4 IS NULL OR drawer_values.measured_at >= ?4)
          AND (?5 IS NULL OR drawer_values.measured_at <= ?5)
          ORDER BY drawer_values.measured_at DESC, drawer_values.id DESC LIMIT ?6"
    ))
    .bind(drawer_id)
    .bind(json!([key]).to_string())
    .bind(item_id)
    .bind(from)
    .bind(to)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// The newest one of an item in each of its series, in no particular order.
pub async fn newest_of_item(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    item_id: &str,
) -> sqlx::Result<Vec<NewestValue>> {
    sqlx::query_as(concat!(
        "SELECT * FROM (",
        select!(
            ", COUNT(*) OVER (PARTITION BY drawer_series.id) AS value_count,
             ROW_NUMBER() OVER (PARTITION BY drawer_series.id
                                ORDER BY drawer_values.measured_at DESC,
                                         drawer_values.id DESC) AS place"
        ),
        ") WHERE place = 1"
    ))
    .bind(drawer_id)
    .bind(None::<String>)
    .bind(item_id)
    .fetch_all(db)
    .await
}

/// The newest times at which an item has values, the newest first.
pub async fn moments_of_item(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    item_id: &str,
    limit: u32,
) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT DISTINCT drawer_values.measured_at FROM drawer_values
         JOIN drawer_items ON drawer_items.id = drawer_values.item_id
         WHERE drawer_values.drawer_id = ? AND drawer_values.item_id = ?
           AND drawer_items.trashed_at IS NULL
         ORDER BY drawer_values.measured_at DESC LIMIT ?",
    )
    .bind(drawer_id)
    .bind(item_id)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// Replaces the one of the same series, item and time, which keeps its id. Returns whether there was none.
pub async fn upsert(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    series_id: &str,
    item_id: &str,
    new: &NewValue,
) -> sqlx::Result<bool> {
    let id = Uuid::now_v7().to_string();
    let saved: String = sqlx::query_scalar(
        "INSERT INTO drawer_values
             (id, drawer_id, series_id, item_id, measured_at, value, low, high, note)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (series_id, item_id, measured_at) DO UPDATE
             SET value = excluded.value, low = excluded.low, high = excluded.high,
                 note = excluded.note
         RETURNING id",
    )
    .bind(&id)
    .bind(drawer_id)
    .bind(series_id)
    .bind(item_id)
    .bind(&new.measured_at)
    .bind(new.value)
    .bind(new.low)
    .bind(new.high)
    .bind(&new.note)
    .fetch_one(db)
    .await?;
    Ok(saved == id)
}

/// Returns whether the item had it.
pub async fn delete(db: impl SqliteExecutor<'_>, item_id: &str, id: &str) -> sqlx::Result<bool> {
    let deleted = sqlx::query("DELETE FROM drawer_values WHERE item_id = ? AND id = ?")
        .bind(item_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(deleted.rows_affected() == 1)
}

/// Without those of the items in the trash.
pub async fn has_any(db: impl SqliteExecutor<'_>, drawer_id: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM drawer_items JOIN drawer_values ON drawer_values.item_id = drawer_items.id
             WHERE drawer_items.drawer_id = ? AND drawer_items.trashed_at IS NULL)",
    )
    .bind(drawer_id)
    .fetch_one(db)
    .await
}

/// Also those of the items in the trash.
pub async fn count(db: impl SqliteExecutor<'_>, drawer_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM drawer_series
         JOIN drawer_values ON drawer_values.series_id = drawer_series.id
         WHERE drawer_series.drawer_id = ?",
    )
    .bind(drawer_id)
    .fetch_one(db)
    .await
}

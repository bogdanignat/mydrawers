use sqlx::SqliteExecutor;

/// What an item has in a field, at the date from another one.
#[derive(Debug, sqlx::FromRow)]
pub struct DatedField {
    pub item_id: String,
    pub item_title: String,
    pub measured_at: String,
    /// As it was written: a field can have texts from before it became a number.
    pub raw_value: String,
}

/// Of the items in a drawer that the user can see, which the caller has checked, without those in the trash
/// and those without a value or a real date. `by` is the key of a field, or `due_on`. Only from the days
/// between `from` and `to`, both included, if given. The newest first.
pub async fn dated_fields(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    field: &str,
    by: &str,
    from: Option<&str>,
    to: Option<&str>,
) -> sqlx::Result<Vec<DatedField>> {
    sqlx::query_as(
        "WITH dated AS (
             SELECT id AS item_id, title AS item_title, updated_at,
                    CASE ?2 WHEN 'due_on' THEN due_on
                    ELSE (SELECT value FROM json_each(drawer_items.fields)
                          WHERE key = ?2 AND date(value) = value) END AS measured_at,
                    (SELECT value FROM json_each(drawer_items.fields) WHERE key = ?3) AS raw_value
             FROM drawer_items WHERE drawer_id = ?1 AND trashed_at IS NULL)
         SELECT item_id, item_title, measured_at, raw_value FROM dated
         WHERE measured_at IS NOT NULL AND raw_value IS NOT NULL
           AND (?4 IS NULL OR measured_at >= ?4) AND (?5 IS NULL OR measured_at <= ?5)
         ORDER BY measured_at DESC, updated_at DESC, item_id DESC",
    )
    .bind(drawer_id)
    .bind(by)
    .bind(field)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

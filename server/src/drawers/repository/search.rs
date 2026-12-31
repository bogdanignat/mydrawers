use serde_json::json;
use sqlx::SqliteExecutor;

use super::{
    has_words,
    items::{columns, lacks_file_text},
    visible,
};
use crate::drawers::{
    model::ItemQuery,
    search::{DrawerSearchHit, FoundItem},
};

/// Items outside the trash, in the drawers that the user can see, with all the words, which must be from
/// `fold_search`, and with what `ItemQuery` has about all drawers.
macro_rules! from_found {
    () => {
        concat!(
            " FROM drawer_items JOIN drawers ON drawers.id = drawer_items.drawer_id
              WHERE drawer_items.trashed_at IS NULL AND ",
            has_words!(),
            " AND ",
            visible!(),
            " AND (?3 IS NULL OR drawer_items.due_on >= ?3)
              AND (?4 IS NULL OR drawer_items.due_on <= ?4)
              AND (NOT ?5 OR ",
            lacks_file_text!(),
            ")"
        )
    };
}

/// The last changed first.
pub async fn page(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    words: &[String],
    query: &ItemQuery,
    limit: u32,
) -> sqlx::Result<Vec<FoundItem>> {
    sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        ", drawers.name AS drawer_name, drawers.view_spec",
        from_found!(),
        " ORDER BY drawer_items.updated_at DESC, drawer_items.id DESC LIMIT ?6 OFFSET ?7"
    ))
    .bind(user_id)
    .bind(json!(words).to_string())
    .bind(&query.date_from)
    .bind(&query.date_to)
    .bind(query.filter.missing_file_text)
    .bind(limit)
    .bind(query.filter.offset)
    .fetch_all(db)
    .await
}

/// How many there are on all pages.
pub async fn count(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    words: &[String],
    query: &ItemQuery,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(concat!("SELECT COUNT(*)", from_found!()))
        .bind(user_id)
        .bind(json!(words).to_string())
        .bind(&query.date_from)
        .bind(&query.date_to)
        .bind(query.filter.missing_file_text)
        .fetch_one(db)
        .await
}

/// Items outside the trash, in the drawers that the user can see, with all the words, which must be from
/// `fold_search`. The last changed first.
pub async fn matching(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    words: &[String],
    limit: u32,
) -> sqlx::Result<Vec<DrawerSearchHit>> {
    sqlx::query_as(concat!(
        "SELECT drawer_items.id, drawer_items.drawer_id, drawers.name AS drawer_name,
                drawer_items.title, drawer_items.updated_at
         FROM drawer_items JOIN drawers ON drawers.id = drawer_items.drawer_id
         WHERE drawer_items.trashed_at IS NULL AND ",
        has_words!(),
        " AND ",
        visible!(),
        " ORDER BY drawer_items.updated_at DESC, drawer_items.id DESC LIMIT ?3"
    ))
    .bind(user_id)
    .bind(json!(words).to_string())
    .bind(limit)
    .fetch_all(db)
    .await
}

/// The id and the search key of every item whose key has other characters than ASCII, also in the trash.
pub async fn non_ascii_keys(db: impl SqliteExecutor<'_>) -> sqlx::Result<Vec<(String, String)>> {
    // Only ASCII has as many bytes as characters.
    sqlx::query_as(
        "SELECT id, search_key FROM drawer_items WHERE octet_length(search_key) != length(search_key)",
    )
    .fetch_all(db)
    .await
}

/// Does nothing if the item was changed since `old` was read.
pub async fn replace_key(
    db: impl SqliteExecutor<'_>,
    id: &str,
    old: &str,
    new: &str,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE drawer_items SET search_key = ?3 WHERE id = ?1 AND search_key = ?2")
        .bind(id)
        .bind(old)
        .bind(new)
        .execute(db)
        .await?;
    Ok(())
}

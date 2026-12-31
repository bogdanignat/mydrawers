use serde_json::json;
use sqlx::SqliteExecutor;

use super::visible;
use crate::drawers::search::DrawerSearchHit;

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
         WHERE drawer_items.trashed_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM json_each(?2) AS word
                           WHERE instr(drawer_items.search_key, word.value) = 0)
           AND ",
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

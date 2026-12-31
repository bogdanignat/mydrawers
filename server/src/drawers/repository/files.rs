use serde_json::json;
use sqlx::SqliteExecutor;
use uuid::Uuid;

use super::visible;
use crate::{
    db::now,
    drawers::model::{DrawerFile, ImageType},
};

/// The columns of `DrawerFile`, only for what a user can see and is in the storage.
macro_rules! select_visible {
    () => {
        concat!(
            "SELECT drawer_files.id, drawer_files.item_id, drawer_files.name,
                    drawer_files.size_bytes, drawer_files.image_type,
                    drawer_file_texts.char_count AS text_chars
             FROM drawer_files
             JOIN drawer_items ON drawer_items.id = drawer_files.item_id
             JOIN drawers ON drawers.id = drawer_items.drawer_id
             LEFT JOIN drawer_file_texts ON drawer_file_texts.file_id = drawer_files.id
             WHERE drawer_files.stored_at IS NOT NULL AND drawer_items.trashed_at IS NULL AND ",
            visible!()
        )
    };
}

pub async fn find(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
) -> sqlx::Result<Option<DrawerFile>> {
    sqlx::query_as(concat!(select_visible!(), " AND drawer_files.id = ?2"))
        .bind(user_id)
        .bind(id)
        .fetch_optional(db)
        .await
}

/// The size of a file whose content is in the storage, whoever may see it. Also of one that was just
/// deleted: a backup that has it in its copy of the database can still read it until `sweep`.
pub async fn stored_size(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar("SELECT size_bytes FROM drawer_files WHERE id = ? AND stored_at IS NOT NULL")
        .bind(id)
        .fetch_optional(db)
        .await
}

/// The oldest first.
pub async fn of_items(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    item_ids: &[&str],
) -> sqlx::Result<Vec<DrawerFile>> {
    sqlx::query_as(concat!(
        select_visible!(),
        " AND drawer_files.item_id IN (SELECT value FROM json_each(?2)) ORDER BY drawer_files.id"
    ))
    .bind(user_id)
    .bind(json!(item_ids).to_string())
    .fetch_all(db)
    .await
}

/// A file whose content is not in the storage yet. Returns its id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    item_id: &str,
    name: &str,
    size_bytes: i64,
    image_type: Option<ImageType>,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO drawer_files
             (id, item_id, name, size_bytes, image_type, uploaded_by, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(item_id)
    .bind(name)
    .bind(size_bytes)
    .bind(image_type)
    .bind(user_id)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
}

/// Returns whether the file was still waiting for its content.
pub async fn mark_stored(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<bool> {
    let marked = sqlx::query(
        "UPDATE drawer_files SET stored_at = ?
         WHERE id = ? AND item_id IS NOT NULL AND stored_at IS NULL",
    )
    .bind(now())
    .bind(id)
    .execute(db)
    .await?;
    Ok(marked.rows_affected() == 1)
}

/// Leaves it only to be deleted from the storage.
pub async fn detach(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE drawer_files SET item_id = NULL WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn delete(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM drawer_files WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// The ids of the stored files without an item, and of all those created before this time whose content
/// never came: the newer ones may still be on their way. The first condition is the one of the index.
pub async fn abandoned(
    db: impl SqliteExecutor<'_>,
    created_before: i64,
    limit: u32,
) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT id FROM drawer_files
         WHERE (item_id IS NULL OR stored_at IS NULL) AND (stored_at IS NOT NULL OR created_at < ?)
         ORDER BY id LIMIT ?",
    )
    .bind(created_before)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// Also counts those that are being uploaded, if they were created since this time.
pub async fn count(
    db: impl SqliteExecutor<'_>,
    item_id: &str,
    in_flight_since: i64,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM drawer_files
         WHERE item_id = ? AND (stored_at IS NOT NULL OR created_at >= ?)",
    )
    .bind(item_id)
    .bind(in_flight_since)
    .fetch_one(db)
    .await
}

/// How large the files in all drawers of this user are together, whoever added them, with those in the
/// trash. Counts the same ones as `count`.
pub async fn total_bytes(
    db: impl SqliteExecutor<'_>,
    owner_id: &str,
    in_flight_since: i64,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COALESCE(SUM(drawer_files.size_bytes), 0) FROM drawer_files
         JOIN drawer_items ON drawer_items.id = drawer_files.item_id
         JOIN drawers ON drawers.id = drawer_items.drawer_id
         WHERE drawers.owner_id = ?
           AND (drawer_files.stored_at IS NOT NULL OR drawer_files.created_at >= ?)",
    )
    .bind(owner_id)
    .bind(in_flight_since)
    .fetch_one(db)
    .await
}

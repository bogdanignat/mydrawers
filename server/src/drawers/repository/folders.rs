//! Folders of a drawer that the user can see, which the caller has checked.

use sqlx::SqliteExecutor;
use uuid::Uuid;

use crate::{actor::fold, db::now, drawers::model::Folder};

pub async fn list(db: impl SqliteExecutor<'_>, drawer_id: &str) -> sqlx::Result<Vec<Folder>> {
    sqlx::query_as(
        "SELECT id, drawer_id, parent_id, name, created_at, updated_at
         FROM drawer_folders WHERE drawer_id = ? ORDER BY name_key, id",
    )
    .bind(drawer_id)
    .fetch_all(db)
    .await
}

/// Only if it is in this drawer.
pub async fn find(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    id: &str,
) -> sqlx::Result<Option<Folder>> {
    sqlx::query_as(
        "SELECT id, drawer_id, parent_id, name, created_at, updated_at
         FROM drawer_folders WHERE drawer_id = ? AND id = ?",
    )
    .bind(drawer_id)
    .bind(id)
    .fetch_optional(db)
    .await
}

pub async fn count(db: impl SqliteExecutor<'_>, drawer_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM drawer_folders WHERE drawer_id = ?")
        .bind(drawer_id)
        .fetch_one(db)
        .await
}

/// The folders that have items, with how many. Items in the trash do not count.
pub async fn item_counts(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
) -> sqlx::Result<Vec<(String, i64)>> {
    sqlx::query_as(
        "SELECT folder_id, COUNT(*) FROM drawer_items
         WHERE drawer_id = ? AND folder_id IS NOT NULL AND trashed_at IS NULL
         GROUP BY folder_id",
    )
    .bind(drawer_id)
    .fetch_all(db)
    .await
}

pub async fn insert(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    parent_id: Option<&str>,
    name: &str,
) -> sqlx::Result<Folder> {
    sqlx::query_as(
        "INSERT INTO drawer_folders (id, drawer_id, parent_id, name, name_key, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
         RETURNING id, drawer_id, parent_id, name, created_at, updated_at",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(drawer_id)
    .bind(parent_id)
    .bind(name)
    .bind(fold(name))
    .bind(now())
    .fetch_one(db)
    .await
}

/// Writes the name and the parent of an existing folder.
pub async fn update(db: impl SqliteExecutor<'_>, folder: &Folder) -> sqlx::Result<Folder> {
    sqlx::query_as(
        "UPDATE drawer_folders SET parent_id = ?, name = ?, name_key = ?, updated_at = ?
         WHERE drawer_id = ? AND id = ?
         RETURNING id, drawer_id, parent_id, name, created_at, updated_at",
    )
    .bind(&folder.parent_id)
    .bind(&folder.name)
    .bind(fold(&folder.name))
    .bind(now())
    .bind(&folder.drawer_id)
    .bind(&folder.id)
    .fetch_one(db)
    .await
}

/// Items in the trash do not count.
pub async fn is_empty(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT 1 FROM drawer_folders WHERE parent_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM drawer_items WHERE folder_id = ?1 AND trashed_at IS NULL)",
    )
    .bind(id)
    .fetch_one(db)
    .await
}

pub async fn delete(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM drawer_folders WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

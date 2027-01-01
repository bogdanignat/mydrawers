use sqlx::SqliteExecutor;
use uuid::Uuid;

use crate::{
    db::now,
    notes::{input::fold, model::Folder},
};

pub async fn list(db: impl SqliteExecutor<'_>, owner_id: &str) -> sqlx::Result<Vec<Folder>> {
    sqlx::query_as(
        "SELECT id, parent_id, name, created_at, updated_at
         FROM folders WHERE owner_id = ? ORDER BY name_key, id",
    )
    .bind(owner_id)
    .fetch_all(db)
    .await
}

/// The folders that have notes, with how many. Notes in the trash do not count.
pub async fn note_counts(
    db: impl SqliteExecutor<'_>,
    owner_id: &str,
) -> sqlx::Result<Vec<(String, i64)>> {
    sqlx::query_as(
        "SELECT folder_id, COUNT(*) FROM notes
         WHERE owner_id = ? AND folder_id IS NOT NULL AND deleted_at IS NULL
         GROUP BY folder_id",
    )
    .bind(owner_id)
    .fetch_all(db)
    .await
}

pub async fn find(
    db: impl SqliteExecutor<'_>,
    owner_id: &str,
    id: &str,
) -> sqlx::Result<Option<Folder>> {
    sqlx::query_as(
        "SELECT id, parent_id, name, created_at, updated_at
         FROM folders WHERE owner_id = ? AND id = ?",
    )
    .bind(owner_id)
    .bind(id)
    .fetch_optional(db)
    .await
}

pub async fn insert(
    db: impl SqliteExecutor<'_>,
    owner_id: &str,
    parent_id: Option<&str>,
    name: &str,
) -> sqlx::Result<Folder> {
    sqlx::query_as(
        "INSERT INTO folders (id, owner_id, parent_id, name, name_key, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
         RETURNING id, parent_id, name, created_at, updated_at",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(owner_id)
    .bind(parent_id)
    .bind(name)
    .bind(fold(name))
    .bind(now())
    .fetch_one(db)
    .await
}

/// Writes the name and the parent of an existing folder.
pub async fn update(
    db: impl SqliteExecutor<'_>,
    owner_id: &str,
    id: &str,
    parent_id: Option<&str>,
    name: &str,
) -> sqlx::Result<Folder> {
    sqlx::query_as(
        "UPDATE folders SET parent_id = ?, name = ?, name_key = ?, updated_at = ?
         WHERE owner_id = ? AND id = ?
         RETURNING id, parent_id, name, created_at, updated_at",
    )
    .bind(parent_id)
    .bind(name)
    .bind(fold(name))
    .bind(now())
    .bind(owner_id)
    .bind(id)
    .fetch_one(db)
    .await
}

/// Notes in the trash do not count.
pub async fn is_empty(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT 1 FROM folders WHERE parent_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM notes WHERE folder_id = ?1 AND deleted_at IS NULL)",
    )
    .bind(id)
    .fetch_one(db)
    .await
}

pub async fn delete(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM folders WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

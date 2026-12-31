use sqlx::SqliteExecutor;

use crate::{
    actor::fold_search,
    db::now,
    drawers::model::{Actor, FileText},
};

/// Of a file that the user can see, which the caller has checked.
pub async fn find(db: impl SqliteExecutor<'_>, file_id: &str) -> sqlx::Result<Option<FileText>> {
    sqlx::query_as(
        "SELECT content_md, actor_type, actor_id, actor_label, updated_at
         FROM drawer_file_texts WHERE file_id = ?",
    )
    .bind(file_id)
    .fetch_optional(db)
    .await
}

/// Replaces the one that the file has. The file must be on this item.
pub async fn save(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    item_id: &str,
    file_id: &str,
    content_md: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO drawer_file_texts
             (file_id, item_id, content_md, search_key, char_count, size_bytes, actor_type, actor_id,
              actor_label, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (file_id) DO UPDATE SET
             content_md = excluded.content_md, search_key = excluded.search_key,
             char_count = excluded.char_count, size_bytes = excluded.size_bytes,
             actor_type = excluded.actor_type, actor_id = excluded.actor_id,
             actor_label = excluded.actor_label, updated_at = excluded.updated_at",
    )
    .bind(file_id)
    .bind(item_id)
    .bind(content_md)
    .bind(fold_search(content_md))
    .bind(content_md.chars().count() as i64)
    .bind(content_md.len() as i64)
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn delete(db: impl SqliteExecutor<'_>, file_id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM drawer_file_texts WHERE file_id = ?")
        .bind(file_id)
        .execute(db)
        .await?;
    Ok(())
}

/// How large the texts in all drawers of this user are together, whoever wrote them, with those in the
/// trash.
pub async fn total_bytes(db: impl SqliteExecutor<'_>, owner_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COALESCE(SUM(drawer_file_texts.size_bytes), 0) FROM drawer_file_texts
         JOIN drawer_items ON drawer_items.id = drawer_file_texts.item_id
         JOIN drawers ON drawers.id = drawer_items.drawer_id
         WHERE drawers.owner_id = ?",
    )
    .bind(owner_id)
    .fetch_one(db)
    .await
}

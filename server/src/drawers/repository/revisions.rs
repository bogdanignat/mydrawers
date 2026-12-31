//! What the items had before. `after` leaves out what was replaced until then; the caller decides it.

use serde_json::json;
use sqlx::SqliteExecutor;
use uuid::Uuid;

use crate::{
    db::now,
    drawers::model::{Actor, Item, ItemRevision, ItemRevisionInfo},
};

/// Saves the content that `actor` is about to replace.
pub async fn insert(db: impl SqliteExecutor<'_>, actor: &Actor, item: &Item) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO drawer_item_revisions
             (id, item_id, version, title, notes, fields, due_on, remind_days_before, actor_type,
              actor_id, actor_label, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(&item.id)
    .bind(item.version)
    .bind(&item.content.title)
    .bind(&item.content.notes)
    .bind(json!(item.content.fields).to_string())
    .bind(&item.content.due_on)
    .bind(item.content.remind_days_before)
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

/// Newest first.
pub async fn list(
    db: impl SqliteExecutor<'_>,
    item_id: &str,
    after: Option<i64>,
) -> sqlx::Result<Vec<ItemRevisionInfo>> {
    sqlx::query_as(
        "SELECT version, title, actor_type, actor_id, actor_label, created_at
         FROM drawer_item_revisions
         WHERE item_id = ?1 AND (?2 IS NULL OR created_at > ?2) ORDER BY version DESC",
    )
    .bind(item_id)
    .bind(after)
    .fetch_all(db)
    .await
}

pub async fn find(
    db: impl SqliteExecutor<'_>,
    item_id: &str,
    version: i64,
    after: Option<i64>,
) -> sqlx::Result<Option<ItemRevision>> {
    sqlx::query_as(
        "SELECT version, title, notes, fields, due_on, remind_days_before, actor_type, actor_id,
                actor_label, created_at
         FROM drawer_item_revisions
         WHERE item_id = ?1 AND version = ?2 AND (?3 IS NULL OR created_at > ?3)",
    )
    .bind(item_id)
    .bind(version)
    .bind(after)
    .fetch_optional(db)
    .await
}

/// When something in the drawer was last replaced, also in the items from the trash.
pub async fn latest_in_drawer(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT MAX(drawer_item_revisions.created_at)
         FROM drawer_item_revisions
         JOIN drawer_items ON drawer_items.id = drawer_item_revisions.item_id
         WHERE drawer_items.drawer_id = ?",
    )
    .bind(drawer_id)
    .fetch_one(db)
    .await
}

/// Keeps the newest `keep`, those created since `recent` up to `max`, and nothing else.
pub async fn prune(
    db: impl SqliteExecutor<'_>,
    item_id: &str,
    keep: i64,
    recent: i64,
    max: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM drawer_item_revisions WHERE id IN (
             SELECT id FROM (
                 SELECT id, created_at, ROW_NUMBER() OVER (ORDER BY version DESC) AS position
                 FROM drawer_item_revisions WHERE item_id = ?1
             )
             WHERE position > ?4 OR (position > ?2 AND created_at < ?3)
         )",
    )
    .bind(item_id)
    .bind(keep)
    .bind(recent)
    .bind(max)
    .execute(db)
    .await?;
    Ok(())
}

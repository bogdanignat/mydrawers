//! In a pair of items, the smaller id is always first, as the table requires.

use sqlx::SqliteExecutor;

use super::visible;
use crate::{
    db::now,
    drawers::model::{Actor, LinkedItem},
};

/// The items linked to this one, only those that the user can see and that are not in the trash.
pub async fn of_item(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    item_id: &str,
) -> sqlx::Result<Vec<LinkedItem>> {
    sqlx::query_as(concat!(
        "SELECT drawers.id AS drawer_id, drawers.name AS drawer_name, drawer_items.id AS item_id,
                drawer_items.title
         FROM drawer_item_links
         JOIN drawer_items ON drawer_items.id = CASE WHEN item_a = ?2 THEN item_b ELSE item_a END
         JOIN drawers ON drawers.id = drawer_items.drawer_id
         WHERE (item_a = ?2 OR item_b = ?2) AND drawer_items.trashed_at IS NULL AND ",
        visible!(),
        " ORDER BY drawer_item_links.created_at, drawer_items.id"
    ))
    .bind(user_id)
    .bind(item_id)
    .fetch_all(db)
    .await
}

/// Whether the link is new.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    (item_a, item_b): (&str, &str),
) -> sqlx::Result<bool> {
    let inserted = sqlx::query(
        "INSERT INTO drawer_item_links
             (item_a, item_b, actor_type, actor_id, actor_label, created_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (item_a, item_b) DO NOTHING",
    )
    .bind(item_a)
    .bind(item_b)
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(now())
    .execute(db)
    .await?;
    Ok(inserted.rows_affected() > 0)
}

/// Whether there was such a link.
pub async fn delete(
    db: impl SqliteExecutor<'_>,
    (item_a, item_b): (&str, &str),
) -> sqlx::Result<bool> {
    let deleted = sqlx::query("DELETE FROM drawer_item_links WHERE item_a = ? AND item_b = ?")
        .bind(item_a)
        .bind(item_b)
        .execute(db)
        .await?;
    Ok(deleted.rows_affected() > 0)
}

/// Also those to items that are in the trash or that a user cannot see.
pub async fn count(db: impl SqliteExecutor<'_>, item_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM drawer_item_links WHERE item_a = ?1 OR item_b = ?1")
        .bind(item_id)
        .fetch_one(db)
        .await
}

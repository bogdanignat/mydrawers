use sqlx::SqliteExecutor;
use uuid::Uuid;

use crate::{
    db::now,
    drawers::model::{Actor, Comment},
    notes::cursor::Cursor,
};

/// The columns of `Comment`, on an item that the user can see, which the caller has checked.
macro_rules! select {
    () => {
        "SELECT drawer_comments.id, drawer_comments.text, drawer_comments.actor_type,
                drawer_comments.actor_id, drawer_comments.actor_label, users.name AS author_name,
                drawer_comments.created_at
         FROM drawer_comments JOIN users ON users.id = drawer_comments.actor_id
         WHERE drawer_comments.item_id = ?1"
    };
}

/// The newest first, after the cursor.
pub async fn newest(
    db: impl SqliteExecutor<'_>,
    item_id: &str,
    cursor: Option<&Cursor>,
    limit: u32,
) -> sqlx::Result<Vec<Comment>> {
    sqlx::query_as(concat!(
        select!(),
        " AND (?2 IS NULL OR (drawer_comments.created_at, drawer_comments.id) < (?2, ?3))
          ORDER BY drawer_comments.created_at DESC, drawer_comments.id DESC LIMIT ?4"
    ))
    .bind(item_id)
    .bind(cursor.map(|cursor| cursor.updated_at))
    .bind(cursor.map(|cursor| &cursor.id))
    .bind(limit)
    .fetch_all(db)
    .await
}

/// Only if it is on this item.
pub async fn find(
    db: impl SqliteExecutor<'_>,
    item_id: &str,
    id: &str,
) -> sqlx::Result<Option<Comment>> {
    sqlx::query_as(concat!(select!(), " AND drawer_comments.id = ?2"))
        .bind(item_id)
        .bind(id)
        .fetch_optional(db)
        .await
}

/// Returns its id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    item_id: &str,
    text: &str,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO drawer_comments
             (id, item_id, actor_type, actor_id, actor_label, text, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(item_id)
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(text)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
}

pub async fn delete(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM drawer_comments WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn count(db: impl SqliteExecutor<'_>, item_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM drawer_comments WHERE item_id = ?")
        .bind(item_id)
        .fetch_one(db)
        .await
}

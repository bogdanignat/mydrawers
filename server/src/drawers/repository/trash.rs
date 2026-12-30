//! Moving drawers and items to the trash and back, and what their owner has there. Only these queries
//! see the trash, so each of them that reads is only for the owner.

use sqlx::SqliteExecutor;

use crate::{
    db::now,
    drawers::model::{Actor, TrashedDrawer, TrashedItem},
    notes::cursor::Cursor,
};

/// Like any other change, raises the version and records who made it.
macro_rules! change {
    ($table:literal, $change:literal) => {
        concat!(
            "UPDATE ",
            $table,
            " SET ",
            $change,
            ", version = version + 1, updated_at = ?1, last_actor_type = ?2, last_actor_id = ?3,
               last_actor_label = ?4
             WHERE id = ?5"
        )
    };
}

/// Its items stay as they are.
pub async fn put_drawer(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> sqlx::Result<()> {
    run(db, change!("drawers", "trashed_at = ?1"), actor, id).await
}

/// Private, whoever saw it before. Its chosen members are not removed here.
pub async fn restore_drawer(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    id: &str,
) -> sqlx::Result<()> {
    let sql = change!("drawers", "trashed_at = NULL, visibility = 'private'");
    run(db, sql, actor, id).await
}

pub async fn put_item(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> sqlx::Result<()> {
    run(db, change!("drawer_items", "trashed_at = ?1"), actor, id).await
}

pub async fn restore_item(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    id: &str,
) -> sqlx::Result<()> {
    let sql = change!("drawer_items", "trashed_at = NULL");
    run(db, sql, actor, id).await
}

async fn run(
    db: impl SqliteExecutor<'_>,
    sql: &'static str,
    actor: &Actor,
    id: &str,
) -> sqlx::Result<()> {
    sqlx::query(sql)
        .bind(now())
        .bind(actor.kind)
        .bind(&actor.user.id)
        .bind(&actor.label)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Whether a drawer of this owner is in the trash, if he has it.
pub async fn has_drawer(
    db: impl SqliteExecutor<'_>,
    owner_id: &str,
    id: &str,
) -> sqlx::Result<Option<bool>> {
    sqlx::query_scalar("SELECT trashed_at IS NOT NULL FROM drawers WHERE owner_id = ? AND id = ?")
        .bind(owner_id)
        .bind(id)
        .fetch_optional(db)
        .await
}

/// Whether the drawer of an item is in the trash, then whether the item itself is, if it is in this
/// drawer of this owner.
pub async fn has_item(
    db: impl SqliteExecutor<'_>,
    owner_id: &str,
    drawer_id: &str,
    id: &str,
) -> sqlx::Result<Option<(bool, bool)>> {
    sqlx::query_as(
        "SELECT drawers.trashed_at IS NOT NULL, drawer_items.trashed_at IS NOT NULL
         FROM drawer_items JOIN drawers ON drawers.id = drawer_items.drawer_id
         WHERE drawers.owner_id = ? AND drawers.id = ? AND drawer_items.id = ?",
    )
    .bind(owner_id)
    .bind(drawer_id)
    .bind(id)
    .fetch_optional(db)
    .await
}

/// The last ones moved there first.
pub async fn drawers(
    db: impl SqliteExecutor<'_>,
    owner_id: &str,
) -> sqlx::Result<Vec<TrashedDrawer>> {
    sqlx::query_as(
        "SELECT id, name, trashed_at FROM drawers WHERE owner_id = ? AND trashed_at IS NOT NULL
         ORDER BY trashed_at DESC, id DESC",
    )
    .bind(owner_id)
    .fetch_all(db)
    .await
}

/// Only those of active drawers. The last ones moved there first, after `cursor`.
pub async fn items(
    db: impl SqliteExecutor<'_>,
    owner_id: &str,
    cursor: Option<&Cursor>,
    limit: u32,
) -> sqlx::Result<Vec<TrashedItem>> {
    sqlx::query_as(
        "SELECT drawer_items.id, drawer_items.title, drawer_items.drawer_id,
                drawers.name AS drawer_name, drawer_items.trashed_at
         FROM drawer_items JOIN drawers ON drawers.id = drawer_items.drawer_id
         WHERE drawers.owner_id = ?1 AND drawers.trashed_at IS NULL
           AND drawer_items.trashed_at IS NOT NULL
           AND (?2 IS NULL OR (drawer_items.trashed_at, drawer_items.id) < (?2, ?3))
         ORDER BY drawer_items.trashed_at DESC, drawer_items.id DESC LIMIT ?4",
    )
    .bind(owner_id)
    .bind(cursor.map(|cursor| cursor.updated_at))
    .bind(cursor.map(|cursor| &cursor.id))
    .bind(limit)
    .fetch_all(db)
    .await
}

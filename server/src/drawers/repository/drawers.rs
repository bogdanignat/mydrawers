use serde_json::json;
use sqlx::SqliteExecutor;
use uuid::Uuid;

use super::visible;
use crate::{
    db::now,
    drawers::model::{Actor, Drawer, ViewSpec, Visibility},
};

/// The columns of `Drawer`, only for what a user can see.
macro_rules! select_visible {
    () => {
        concat!(
            "SELECT drawers.id, drawers.owner_id, users.name AS owner_name, drawers.name,
                    drawers.visibility, drawers.view_spec, drawers.history_from, drawers.version,
                    (SELECT COUNT(*) FROM drawer_items
                     WHERE drawer_items.drawer_id = drawers.id
                       AND drawer_items.trashed_at IS NULL) AS item_count,
                    (SELECT json_group_array(json_object('id', people.id, 'name', people.name)
                                             ORDER BY people.id)
                     FROM drawer_members JOIN users AS people ON people.id = drawer_members.user_id
                     WHERE drawer_members.drawer_id = drawers.id) AS members,
                    drawers.last_actor_type AS actor_type, drawers.last_actor_id AS actor_id,
                    drawers.last_actor_label AS actor_label, drawers.created_at, drawers.updated_at
             FROM drawers JOIN users ON users.id = drawers.owner_id
             WHERE ",
            visible!()
        )
    };
}

pub async fn find(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
) -> sqlx::Result<Option<Drawer>> {
    sqlx::query_as(concat!(select_visible!(), " AND drawers.id = ?2"))
        .bind(user_id)
        .bind(id)
        .fetch_optional(db)
        .await
}

/// The oldest first.
pub async fn visible(db: impl SqliteExecutor<'_>, user_id: &str) -> sqlx::Result<Vec<Drawer>> {
    sqlx::query_as(concat!(select_visible!(), " ORDER BY drawers.id"))
        .bind(user_id)
        .fetch_all(db)
        .await
}

/// Version 1 of a drawer owned by the actor. Returns its id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    name: &str,
    visibility: Visibility,
    view_spec: &ViewSpec,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO drawers
             (id, owner_id, name, visibility, view_spec, version, last_actor_type, last_actor_id,
              last_actor_label, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?2, ?7, ?8, ?8)",
    )
    .bind(&id)
    .bind(&actor.user.id)
    .bind(name)
    .bind(visibility)
    .bind(json!(view_spec).to_string())
    .bind(actor.kind)
    .bind(&actor.label)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
}

/// Writes what can be changed in a drawer, without its members, as its next version, which it returns.
pub async fn update(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    drawer: &Drawer,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "UPDATE drawers SET name = ?, visibility = ?, view_spec = ?, history_from = ?,
             version = version + 1, updated_at = ?, last_actor_type = ?, last_actor_id = ?,
             last_actor_label = ?
         WHERE id = ? RETURNING version",
    )
    .bind(&drawer.name)
    .bind(drawer.visibility)
    .bind(json!(drawer.view_spec).to_string())
    .bind(drawer.history_from)
    .bind(now())
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(&drawer.id)
    .fetch_one(db)
    .await
}

/// With its items.
pub async fn delete(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM drawers WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Also those in the trash.
pub async fn count(db: impl SqliteExecutor<'_>, owner_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM drawers WHERE owner_id = ?")
        .bind(owner_id)
        .fetch_one(db)
        .await
}

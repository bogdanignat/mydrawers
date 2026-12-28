//! All SQL about memories. In every query that reads them for a user, `?1` is that user.

use sqlx::SqliteExecutor;
use uuid::Uuid;

use super::model::{Actor, Memory, Visibility};
use crate::{actor::fold, db::now};

/// The columns of `Memory`, only for what a user can see: his own memories and the shared ones.
macro_rules! select_visible {
    () => {
        "SELECT memories.id, memories.owner_id, users.name AS owner_name, memories.visibility,
                memories.topic, memories.text, memories.version,
                memories.last_actor_type AS actor_type, memories.last_actor_id AS actor_id,
                memories.last_actor_label AS actor_label, memories.created_at, memories.updated_at
         FROM memories JOIN users ON users.id = memories.owner_id
         WHERE (memories.owner_id = ?1 OR memories.visibility = 'shared')"
    };
}

pub async fn find(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
) -> sqlx::Result<Option<Memory>> {
    sqlx::query_as(concat!(select_visible!(), " AND memories.id = ?2"))
        .bind(user_id)
        .bind(id)
        .fetch_optional(db)
        .await
}

/// Those with all the words, which must be folded, and with this visibility, if given. The last
/// changed first.
pub async fn matching(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    words: &[String],
    visibility: Option<Visibility>,
    limit: u32,
) -> sqlx::Result<Vec<Memory>> {
    sqlx::query_as(concat!(
        select_visible!(),
        " AND NOT EXISTS (SELECT 1 FROM json_each(?2) AS word
                          WHERE instr(memories.search_key, word.value) = 0)
          AND (?3 IS NULL OR memories.visibility = ?3)
          ORDER BY memories.updated_at DESC, memories.id DESC LIMIT ?4"
    ))
    .bind(user_id)
    .bind(serde_json::json!(words).to_string())
    .bind(visibility)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// Version 1 of a memory owned by the actor. Returns its id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    topic: &str,
    text: &str,
    visibility: Visibility,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO memories
             (id, owner_id, visibility, topic, text, search_key, version, last_actor_type,
              last_actor_id, last_actor_label, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?2, ?8, ?9, ?9)",
    )
    .bind(&id)
    .bind(&actor.user.id)
    .bind(visibility)
    .bind(topic)
    .bind(text)
    .bind(search_key(topic, text))
    .bind(actor.kind)
    .bind(&actor.label)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
}

/// Writes what can be changed in a memory as its next version, which it returns.
pub async fn update(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    memory: &Memory,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "UPDATE memories SET visibility = ?, topic = ?, text = ?, search_key = ?,
             version = version + 1, updated_at = ?, last_actor_type = ?, last_actor_id = ?,
             last_actor_label = ?
         WHERE id = ? RETURNING version",
    )
    .bind(memory.visibility)
    .bind(&memory.topic)
    .bind(&memory.text)
    .bind(search_key(&memory.topic, &memory.text))
    .bind(now())
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(&memory.id)
    .fetch_one(db)
    .await
}

pub async fn delete(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM memories WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn count(db: impl SqliteExecutor<'_>, owner_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE owner_id = ?")
        .bind(owner_id)
        .fetch_one(db)
        .await
}

fn search_key(topic: &str, text: &str) -> String {
    fold(&format!("{topic} {text}"))
}

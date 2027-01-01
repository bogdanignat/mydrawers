//! All SQL about memories. In every query that reads them for a user, `?1` is that user.

use sqlx::{SqliteConnection, SqliteExecutor};
use uuid::Uuid;

use super::model::{Actor, Content, Memory, Visibility};
use crate::{actor::fold, db::now};

/// The number of the current version of the row of `memories`.
macro_rules! current_version {
    () => {
        "(SELECT MAX(version) FROM memory_versions WHERE memory_id = memories.id)"
    };
}

/// The columns of `Memory`, for every version of every memory.
macro_rules! select_versions {
    () => {
        concat!(
            "SELECT memories.id, memories.owner_id, users.name AS owner_name, versions.visibility,
                    versions.topic, versions.text, versions.version, versions.version = ",
            current_version!(),
            " AS is_current, versions.last_actor_type AS actor_type,
                    versions.last_actor_id AS actor_id, versions.last_actor_label AS actor_label,
                    memories.created_at, versions.updated_at
             FROM memories JOIN users ON users.id = memories.owner_id
                 JOIN memory_versions AS versions ON versions.memory_id = memories.id"
        )
    };
}

/// Only the current versions, and of them only what a user can see: his own memories and the shared
/// ones. An old version never decides who sees a memory.
macro_rules! select_visible {
    () => {
        concat!(
            select_versions!(),
            " WHERE versions.version = ",
            current_version!(),
            " AND (memories.owner_id = ?1 OR versions.visibility = 'shared')"
        )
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
                          WHERE instr(versions.search_key, word.value) = 0)
          AND (?3 IS NULL OR versions.visibility = ?3)
          ORDER BY versions.updated_at DESC, memories.id DESC LIMIT ?4"
    ))
    .bind(user_id)
    .bind(serde_json::json!(words).to_string())
    .bind(visibility)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// The shared ones: only those with this topic, or only the others. The topic must be folded and ASCII,
/// because `lower` folds nothing else. The last changed first.
pub async fn shared(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    topic: &str,
    has_topic: bool,
    limit: u32,
) -> sqlx::Result<Vec<Memory>> {
    sqlx::query_as(concat!(
        select_visible!(),
        " AND versions.visibility = 'shared' AND (lower(versions.topic) = ?2) = ?3
          ORDER BY versions.updated_at DESC, memories.id DESC LIMIT ?4"
    ))
    .bind(user_id)
    .bind(topic)
    .bind(has_topic)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// Those that the user can see with the visibility and the search key of `content`. The last changed
/// last.
pub async fn with_key_of(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    content: &Content,
) -> sqlx::Result<Vec<Memory>> {
    sqlx::query_as(concat!(
        select_visible!(),
        " AND versions.visibility = ?2 AND versions.search_key = ?3
          ORDER BY versions.updated_at, memories.id"
    ))
    .bind(user_id)
    .bind(content.visibility)
    .bind(search_key(content))
    .fetch_all(db)
    .await
}

/// All versions of a memory that the user owns, the newest first.
pub async fn versions(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
    limit: u32,
) -> sqlx::Result<Vec<Memory>> {
    sqlx::query_as(concat!(
        select_versions!(),
        " WHERE memories.owner_id = ?1 AND memories.id = ?2
          ORDER BY versions.version DESC LIMIT ?3"
    ))
    .bind(user_id)
    .bind(id)
    .bind(limit)
    .fetch_all(db)
    .await
}

fn search_key(content: &Content) -> String {
    fold(&format!("{} {}", content.topic, content.text))
}

/// Version 1 of a memory owned by the actor. Returns its id.
pub async fn insert(
    db: &mut SqliteConnection,
    actor: &Actor,
    content: &Content,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query("INSERT INTO memories (id, owner_id, created_at) VALUES (?, ?, ?)")
        .bind(&id)
        .bind(&actor.user.id)
        .bind(now())
        .execute(&mut *db)
        .await?;
    insert_version(db, actor, &id, 1, content).await?;
    Ok(id)
}

pub async fn insert_version(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    id: &str,
    version: i64,
    content: &Content,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO memory_versions
             (memory_id, version, visibility, topic, text, search_key, last_actor_type,
              last_actor_id, last_actor_label, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(version)
    .bind(content.visibility)
    .bind(&content.topic)
    .bind(&content.text)
    .bind(search_key(content))
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

/// With all its versions.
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

/// Not the same as the number of the last version: older ones may be lost.
pub async fn count_versions(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM memory_versions WHERE memory_id = ?")
        .bind(id)
        .fetch_one(db)
        .await
}

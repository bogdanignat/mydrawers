//! Memories, through their service and through the MCP tools.

#[path = "../common/mod.rs"]
mod common;

mod access;
mod batch;
mod changes;
mod history;
mod start;
mod tools;

use common::family::Family;
use mydrawers::memory::{
    Error, Result,
    model::{Actor, Content, Memory, MemoryUpdate, Visibility},
    service,
};
use sqlx::SqlitePool;

fn fact(topic: &str, text: &str, visibility: Visibility) -> Content {
    Content {
        visibility,
        topic: topic.to_owned(),
        text: text.to_owned(),
    }
}

/// A batch of one.
async fn save_one(
    db: &SqlitePool,
    actor: &Actor,
    topic: Option<&str>,
    text: &str,
    visibility: Visibility,
) -> Result<Memory> {
    let new = vec![fact(topic.unwrap_or_default(), text, visibility)];
    let mut saved = service::save(db, actor, new).await?;
    Ok(saved.remove(0).memory)
}

fn text(text: &str) -> MemoryUpdate {
    MemoryUpdate {
        text: Some(text.to_owned()),
        ..MemoryUpdate::default()
    }
}

fn topic(topic: &str) -> MemoryUpdate {
    MemoryUpdate {
        topic: Some(topic.to_owned()),
        ..MemoryUpdate::default()
    }
}

fn visibility(visibility: Visibility) -> MemoryUpdate {
    MemoryUpdate {
        visibility: Some(visibility),
        ..MemoryUpdate::default()
    }
}

/// The texts that the actor finds, in their order.
async fn found(family: &Family, actor: &Actor, query: &str) -> Vec<String> {
    let page = service::list(family.db(), actor, query, None, None).await;
    let memories = page.unwrap().memories.into_iter();
    memories.map(|memory| memory.text).collect()
}

fn outcome<T>(result: Result<T>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(Error::NotFound) => "not found",
        Err(Error::Forbidden) => "forbidden",
        Err(Error::Conflict { .. }) => "conflict",
        Err(Error::Invalid(_) | Error::Full { .. }) => "invalid",
        Err(Error::At { error, .. }) => outcome::<()>(Err(*error)),
        Err(Error::Internal(error)) => panic!("{error:?}"),
    }
}

/// Every column of every version of every memory.
async fn state(family: &Family) -> String {
    let sql = "SELECT coalesce(group_concat(concat_ws('|', id, owner_id, created_at, version,
            visibility, topic, text, search_key, last_actor_type, last_actor_id, last_actor_label,
            updated_at), char(10) ORDER BY id, version), '')
        FROM memories LEFT JOIN memory_versions ON memory_id = id";
    let query = sqlx::query_scalar(sql);
    query.fetch_one(family.db()).await.unwrap()
}

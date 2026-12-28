//! Memories, through their service and through the MCP tools.

#[path = "../common/mod.rs"]
mod common;

mod access;
mod changes;
mod tools;

use common::family::Family;
use mydrawers::memory::{Error, Result};

fn outcome<T>(result: Result<T>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(Error::NotFound) => "not found",
        Err(Error::Forbidden) => "forbidden",
        Err(Error::Conflict { .. }) => "conflict",
        Err(Error::Invalid(_)) => "invalid",
        Err(Error::Internal(error)) => panic!("{error:?}"),
    }
}

/// Every column of every memory.
async fn state(family: &Family) -> String {
    let sql = "SELECT coalesce(group_concat(concat_ws('|', id, owner_id, visibility, topic, text,
            search_key, version, last_actor_type, last_actor_id, last_actor_label, created_at,
            updated_at), char(10) ORDER BY id), '') FROM memories";
    let query = sqlx::query_scalar(sql);
    query.fetch_one(family.db()).await.unwrap()
}

//! Moving items between the folders of their drawer. It raises the version of an item, but its history has
//! only contents, so nothing is added there.

use std::collections::HashSet;

use sqlx::{Sqlite, SqliteConnection, SqlitePool, Transaction};

use super::{
    Result, access, at, folders, invalid,
    model::{Actor, Item},
    repository::items,
};
use crate::actor::begin_write;

const MAX_BATCH: usize = 100;

/// All or none, to this folder or to the top level. Returns each item once, in the order of `ids`; those that
/// are already there stay as they are.
pub async fn move_many(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    ids: &[String],
    folder_id: Option<&str>,
) -> Result<Vec<Item>> {
    if !(1..=MAX_BATCH).contains(&ids.len()) {
        return Err(invalid("Send between 1 and 100 items at once."));
    }
    let (mut tx, actor) = begin(db, actor, drawer_id, folder_id).await?;
    let mut seen = HashSet::new();
    let mut moved = Vec::with_capacity(ids.len());
    for (index, id) in ids.iter().enumerate() {
        if !seen.insert(id) {
            continue;
        }
        let item = put(&mut tx, &actor, drawer_id, id, folder_id).await;
        moved.push(item.map_err(|error| at("item_ids", index, error))?);
    }
    tx.commit().await?;
    Ok(moved)
}

/// Like `move_many`, for one item.
pub async fn move_one(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    folder_id: Option<&str>,
) -> Result<Item> {
    let (mut tx, actor) = begin(db, actor, drawer_id, folder_id).await?;
    let item = put(&mut tx, &actor, drawer_id, item_id, folder_id).await?;
    tx.commit().await?;
    Ok(item)
}

/// `begin_write`, refused if the actor does not see the drawer or the folder is not in it.
async fn begin(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    folder_id: Option<&str>,
) -> Result<(Transaction<'static, Sqlite>, Actor)> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    access::find_drawer(&mut *tx, &actor, drawer_id).await?;
    if let Some(folder_id) = folder_id {
        folders::find_in(&mut *tx, drawer_id, folder_id).await?;
    }
    Ok((tx, actor))
}

async fn put(
    tx: &mut SqliteConnection,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
    folder_id: Option<&str>,
) -> Result<Item> {
    let item = access::find_item_in(&mut *tx, actor, drawer_id, id).await?;
    if item.folder_id.as_deref() == folder_id {
        return Ok(item);
    }
    items::set_folder(&mut *tx, actor, id, folder_id).await?;
    access::find_item(tx, actor, id).await
}

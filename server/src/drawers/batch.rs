//! Changing many items of a drawer at once, and bringing back what they had before.

use std::collections::HashSet;

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Error, Result, access, at, invalid, items,
    model::{Actor, Item, ItemUpdate},
    revisions,
};
use crate::actor::begin_write;

const MAX_BATCH: usize = 50;

#[derive(Debug)]
pub struct BatchItemUpdate {
    pub item_id: String,
    pub expected_version: i64,
    pub update: ItemUpdate,
}

#[derive(Debug)]
pub struct RevertItem {
    pub item_id: String,
    /// Of the revision to bring back.
    pub version: i64,
    pub expected_version: i64,
}

#[derive(Debug)]
pub struct UpdatedBatchItem {
    pub item: Item,
    /// If the item was changed, the version of the revision that has what was replaced.
    pub previous_version: i64,
    pub changed: bool,
}

/// All or none.
pub async fn update_items(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    updates: Vec<BatchItemUpdate>,
) -> Result<Vec<UpdatedBatchItem>> {
    check_ids(updates.iter().map(|entry| &*entry.item_id))?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let drawer = access::find_drawer(&mut *tx, &actor, drawer_id).await?;
    let mut updated = Vec::with_capacity(updates.len());
    for (index, entry) in updates.iter().enumerate() {
        let one = async {
            let (id, version) = (&entry.item_id, entry.expected_version);
            let item = find_current(&mut tx, &actor, drawer_id, id, version).await?;
            let content = items::apply(&drawer.view_spec, &item.content, &entry.update)?;
            let item = items::replace(&mut tx, &actor, item, &content).await?;
            Ok::<_, Error>(UpdatedBatchItem::new(item, version))
        };
        updated.push(one.await.map_err(|error| at("items", index, error))?);
    }
    tx.commit().await?;
    Ok(updated)
}

/// All or none. The content comes back exactly as it was, also if the fields of the drawer have changed
/// since then, so it is not validated again. What it replaces is kept too.
pub async fn revert_items(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    requests: Vec<RevertItem>,
) -> Result<Vec<UpdatedBatchItem>> {
    check_ids(requests.iter().map(|entry| &*entry.item_id))?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let drawer = access::find_drawer(&mut *tx, &actor, drawer_id).await?;
    let mut reverted = Vec::with_capacity(requests.len());
    for (index, entry) in requests.iter().enumerate() {
        let one = async {
            let (id, version) = (&entry.item_id, entry.expected_version);
            let item = find_current(&mut tx, &actor, drawer_id, id, version).await?;
            let old = revisions::find_visible(&mut tx, &actor, &drawer, id, entry.version).await?;
            let item = items::replace(&mut tx, &actor, item, &old.content).await?;
            Ok::<_, Error>(UpdatedBatchItem::new(item, version))
        };
        reverted.push(one.await.map_err(|error| at("items", index, error))?);
    }
    tx.commit().await?;
    Ok(reverted)
}

impl UpdatedBatchItem {
    fn new(item: Item, previous_version: i64) -> Self {
        Self {
            changed: item.version != previous_version,
            item,
            previous_version,
        }
    }
}

fn check_ids<'a>(ids: impl ExactSizeIterator<Item = &'a str>) -> Result<()> {
    if !(1..=MAX_BATCH).contains(&ids.len()) {
        return Err(invalid("Send between 1 and 50 items at once."));
    }
    let mut seen = HashSet::new();
    for (index, id) in ids.enumerate() {
        if !seen.insert(id) {
            let error = invalid("This item is already in the call. Send each item only once.");
            return Err(at("items", index, error));
        }
    }
    Ok(())
}

/// The item, if it is in this drawer and still at `expected_version`.
async fn find_current(
    tx: &mut SqliteConnection,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
    expected_version: i64,
) -> Result<Item> {
    let item = access::find_item_in(tx, actor, drawer_id, id).await?;
    access::check_version("item", item.version, expected_version)?;
    Ok(item)
}

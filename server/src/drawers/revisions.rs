//! What the items had before each change of their content.

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Error, Result, access,
    model::{Actor, Drawer, Item, ItemRevision, ItemRevisionInfo},
    repository::revisions,
};
use crate::db::now;

const KEEP: i64 = 30;
const KEEP_ALL_FOR: i64 = 7 * 24 * 60 * 60;
const MAX: i64 = 100;

/// Newest first.
pub async fn list(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
) -> Result<Vec<ItemRevisionInfo>> {
    // One transaction, so the drawer cannot be shared with others between the queries.
    let mut tx = db.begin().await?;
    let drawer = access::find_drawer(&mut *tx, actor, drawer_id).await?;
    access::find_item_in(&mut *tx, actor, drawer_id, item_id).await?;
    Ok(revisions::list(&mut *tx, item_id, hidden_until(actor, &drawer)).await?)
}

pub async fn read(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    version: i64,
) -> Result<ItemRevision> {
    let mut tx = db.begin().await?;
    let drawer = access::find_drawer(&mut *tx, actor, drawer_id).await?;
    access::find_item_in(&mut *tx, actor, drawer_id, item_id).await?;
    find_visible(&mut tx, actor, &drawer, item_id, version).await
}

/// Saves the content of `item` before `actor` replaces it. Every change can be undone by itself, so
/// unlike for notes, those made one after the other are not joined.
pub(super) async fn save(tx: &mut SqliteConnection, actor: &Actor, item: &Item) -> Result<()> {
    revisions::insert(&mut *tx, actor, item).await?;
    revisions::prune(tx, &item.id, KEEP, now() - KEEP_ALL_FOR, MAX).await?;
    Ok(())
}

/// A revision that the actor may not see does not exist for him. `drawer` must come from
/// `access::find_drawer`, and the item must be in it.
pub(super) async fn find_visible(
    tx: &mut SqliteConnection,
    actor: &Actor,
    drawer: &Drawer,
    item_id: &str,
    version: i64,
) -> Result<ItemRevision> {
    let revision = revisions::find(tx, item_id, version, hidden_until(actor, drawer)).await?;
    revision.ok_or(Error::NotFound("revision"))
}

/// What an item said before others could see it may be private. Nothing is hidden from the owner.
fn hidden_until(actor: &Actor, drawer: &Drawer) -> Option<i64> {
    (drawer.owner_id != actor.user.id).then_some(drawer.history_from)
}

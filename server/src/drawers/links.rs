//! Links between two items, also from different drawers. They have no direction: each item shows the other.
//! Only who sees both items may link or unlink them, and an item shows only the linked ones that the actor
//! sees. Like comments, links do not raise the version of an item.

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Result, access, invalid,
    model::{Actor, LinkedItem},
    repository::links,
};
use crate::actor::begin_write;

/// Counts all links of an item, also those to items that the actor does not see: otherwise the limit
/// would depend on who adds the link.
const MAX_LINKS_PER_ITEM: i64 = 50;

/// The oldest link first.
pub async fn list_for_item(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
) -> Result<Vec<LinkedItem>> {
    // One transaction, so the drawer cannot become private between the queries.
    let mut tx = db.begin().await?;
    access::find_item_in(&mut *tx, actor, drawer_id, item_id).await?;
    Ok(links::of_item(&mut *tx, &actor.user.id, item_id).await?)
}

/// Changes nothing if they are already linked.
pub async fn link(
    db: &SqlitePool,
    actor: &Actor,
    first_drawer_id: &str,
    first_item_id: &str,
    second_drawer_id: &str,
    second_item_id: &str,
) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let first = (first_drawer_id, first_item_id);
    let second = (second_drawer_id, second_item_id);
    let pair = find_pair(&mut tx, &actor, first, second).await?;
    if pair.0 == pair.1 {
        return Err(invalid("An item cannot be linked to itself."));
    }
    if !links::insert(&mut *tx, &actor, pair).await? {
        return Ok(());
    }
    for item_id in [pair.0, pair.1] {
        if links::count(&mut *tx, item_id).await? > MAX_LINKS_PER_ITEM {
            return Err(invalid("An item can have at most 50 links."));
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Whether they were linked.
pub async fn unlink(
    db: &SqlitePool,
    actor: &Actor,
    first_drawer_id: &str,
    first_item_id: &str,
    second_drawer_id: &str,
    second_item_id: &str,
) -> Result<bool> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let first = (first_drawer_id, first_item_id);
    let second = (second_drawer_id, second_item_id);
    let pair = find_pair(&mut tx, &actor, first, second).await?;
    let removed = links::delete(&mut *tx, pair).await?;
    tx.commit().await?;
    Ok(removed)
}

/// The ids of both items, the smaller one first, if the actor sees them and each is in its drawer.
async fn find_pair<'a>(
    tx: &mut SqliteConnection,
    actor: &Actor,
    first: (&str, &'a str),
    second: (&str, &'a str),
) -> Result<(&'a str, &'a str)> {
    for (drawer_id, item_id) in [first, second] {
        access::find_item_in(&mut *tx, actor, drawer_id, item_id).await?;
    }
    Ok((first.1.min(second.1), first.1.max(second.1)))
}

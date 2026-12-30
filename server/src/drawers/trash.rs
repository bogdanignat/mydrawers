//! The trash of drawers and items. Only the owner of a drawer sees what is there, brings it back or
//! deletes it for good; for everyone else, also for an admin, it does not exist. Nothing leaves the
//! trash by itself, and what is there still counts for the limits.

use sqlx::SqlitePool;

use super::{
    Result,
    access::{self, Operation},
    invalid,
    model::{Actor, Trash},
    repository::{drawers, items, members, trash},
};
use crate::{actor::begin_write, notes::cursor::Cursor};

const DEFAULT_ITEMS: u32 = 30;
const MAX_ITEMS: u32 = 100;

/// What the actor can restore: on the first page his drawers, then the items of his other drawers, at
/// most `limit` on a page.
pub async fn list(
    db: &SqlitePool,
    actor: &Actor,
    cursor: Option<&Cursor>,
    limit: Option<u32>,
) -> Result<Trash> {
    let limit = limit.unwrap_or(DEFAULT_ITEMS).clamp(1, MAX_ITEMS);
    // One transaction, so nothing is in both lists or in none.
    let mut tx = db.begin().await?;
    let drawers = match cursor {
        None => trash::drawers(&mut *tx, &actor.user.id).await?,
        Some(_) => Vec::new(),
    };
    // One more than asked for, to know if there is another page.
    let mut items = trash::items(&mut *tx, &actor.user.id, cursor, limit + 1).await?;
    let more = items.len() > limit as usize;
    items.truncate(limit as usize);
    let next = items.last().filter(|_| more).map(|last| Cursor {
        // Moving it to the trash was its last change.
        updated_at: last.trashed_at,
        id: last.id.clone(),
    });
    Ok(Trash {
        drawers,
        items,
        next,
    })
}

pub async fn put_drawer(db: &SqlitePool, actor: &Actor, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let drawer = access::find_drawer(&mut *tx, &actor, id).await?;
    access::check(&actor, &drawer, Operation::Trash)?;
    trash::put_drawer(&mut *tx, &actor, id).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn put_item(db: &SqlitePool, actor: &Actor, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    access::find_item(&mut *tx, &actor, id).await?;
    trash::put_item(&mut *tx, &actor, id).await?;
    tx.commit().await?;
    Ok(())
}

/// It comes back private and without chosen members, so that it is not shared again by mistake. The items
/// that were in the trash by themselves stay there.
pub async fn restore_drawer(db: &SqlitePool, actor: &Actor, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    check_drawer(access::is_in_trash(&mut *tx, &actor, id).await?)?;
    trash::restore_drawer(&mut *tx, &actor, id).await?;
    members::replace(&mut tx, id, &[]).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn restore_item(db: &SqlitePool, actor: &Actor, drawer_id: &str, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    check_item(access::is_item_in_trash(&mut *tx, &actor, drawer_id, id).await?)?;
    trash::restore_item(&mut *tx, &actor, id).await?;
    tx.commit().await?;
    Ok(())
}

/// Deletes a drawer for good, with all its items. Only for the web pages: no AI app may do it. Call
/// `files::sweep_briefly` after it.
pub async fn purge_drawer(db: &SqlitePool, actor: &Actor, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    check_drawer(access::is_in_trash(&mut *tx, &actor, id).await?)?;
    drawers::delete(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(())
}

/// Like `purge_drawer`, for one item.
pub async fn purge_item(db: &SqlitePool, actor: &Actor, drawer_id: &str, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    check_item(access::is_item_in_trash(&mut *tx, &actor, drawer_id, id).await?)?;
    items::delete(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(())
}

fn check_drawer(is_in_trash: bool) -> Result<()> {
    match is_in_trash {
        true => Ok(()),
        false => Err(invalid("This drawer is not in the trash.")),
    }
}

fn check_item((is_drawer_in_trash, is_in_trash): (bool, bool)) -> Result<()> {
    match (is_drawer_in_trash, is_in_trash) {
        (true, _) => Err(invalid(
            "The drawer of this item is in the trash. Restore the drawer first.",
        )),
        (false, false) => Err(invalid("This item is not in the trash.")),
        (false, true) => Ok(()),
    }
}

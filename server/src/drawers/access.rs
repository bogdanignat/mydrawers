//! The only place that decides what an actor may do with a drawer.
//! Whoever sees a drawer may also add and change its items, and move them to the trash.

use sqlx::SqliteExecutor;

use super::{
    Error, Result,
    model::{Actor, Drawer, Item, Visibility},
    repository::{drawers, items, trash},
};
use crate::repo::users::Role;

#[derive(Debug, Clone, Copy)]
pub enum Operation {
    Rename,
    SetView,
    SetMembers,
    Share,
    Unshare,
    Trash,
}

/// The drawer, if the actor may see it. Not even an admin sees the private ones of others, unless their
/// owner has chosen him.
pub async fn find_drawer(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> Result<Drawer> {
    let drawer = drawers::find(db, &actor.user.id, id).await?;
    drawer.ok_or(Error::NotFound("drawer"))
}

/// The item, if the actor may see its drawer.
pub async fn find_item(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> Result<Item> {
    let item = items::find(db, &actor.user.id, id).await?;
    item.ok_or(Error::NotFound("item"))
}

/// Like `find_item`, only if the item is in this drawer.
pub async fn find_item_in(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
) -> Result<Item> {
    let item = find_item(db, actor, id).await?;
    match item.drawer_id == drawer_id {
        true => Ok(item),
        false => Err(Error::NotFound("item")),
    }
}

/// Whether the drawer is in the trash. Only its owner can ask: for the others it does not exist, even if
/// they see it, so that nobody else learns what is in the trash.
pub async fn is_in_trash(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> Result<bool> {
    let is_in_trash = trash::has_drawer(db, &actor.user.id, id).await?;
    is_in_trash.ok_or(Error::NotFound("drawer"))
}

/// Like `is_in_trash`, for the drawer of an item and for the item itself, which must be in it.
pub async fn is_item_in_trash(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
) -> Result<(bool, bool)> {
    let are_in_trash = trash::has_item(db, &actor.user.id, drawer_id, id).await?;
    are_in_trash.ok_or(Error::NotFound("item"))
}

/// `drawer` must come from `find_drawer`.
pub fn check(actor: &Actor, drawer: &Drawer, operation: Operation) -> Result<()> {
    use Operation::*;
    let owns = drawer.owner_id == actor.user.id;
    let allowed = match operation {
        Rename | SetView | SetMembers | Share => owns,
        // In a private drawer, an admin whom the owner has chosen is a member like any other.
        Unshare | Trash => {
            owns || (actor.user.role == Role::Admin && drawer.visibility == Visibility::Shared)
        }
    };
    allowed.then_some(()).ok_or(Error::Forbidden)
}

/// The current version is told only to actors who can see `what`, so call this after the functions
/// that find it.
pub fn check_version(what: &'static str, current_version: i64, expected: i64) -> Result<()> {
    match current_version == expected {
        true => Ok(()),
        false => Err(Error::Conflict {
            what,
            current_version,
        }),
    }
}

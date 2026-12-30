//! The only place that decides what an actor may do with a drawer.
//! Whoever sees a drawer may also add, change and delete its items.

use sqlx::SqliteExecutor;

use super::{
    Error, Result,
    model::{Actor, Drawer, Item, Visibility},
    repository::{drawers, items},
};
use crate::repo::users::Role;

#[derive(Debug, Clone, Copy)]
pub enum Operation {
    Rename,
    SetView,
    SetMembers,
    Share,
    Unshare,
    Delete,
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

/// `drawer` must come from the function above.
pub fn check(actor: &Actor, drawer: &Drawer, operation: Operation) -> Result<()> {
    use Operation::*;
    let owns = drawer.owner_id == actor.user.id;
    let allowed = match operation {
        Rename | SetView | SetMembers | Share => owns,
        // In a private drawer, an admin whom the owner has chosen is a member like any other.
        Unshare | Delete => {
            owns || (actor.user.role == Role::Admin && drawer.visibility == Visibility::Shared)
        }
    };
    allowed.then_some(()).ok_or(Error::Forbidden)
}

/// The current version is told only to actors who can see `what`, so call this after the functions
/// above.
pub fn check_version(what: &'static str, current_version: i64, expected: i64) -> Result<()> {
    match current_version == expected {
        true => Ok(()),
        false => Err(Error::Conflict {
            what,
            current_version,
        }),
    }
}

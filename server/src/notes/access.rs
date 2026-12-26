//! The only place that decides what an actor may do with a note.
//! Whoever sees an active note may also change its title, content and tags.

use sqlx::SqliteExecutor;

use super::{
    Error, Result,
    model::{Actor, Note, NoteInfo},
    repository::notes,
};
use crate::repo::users::Role;

#[derive(Debug, Clone, Copy)]
pub enum Operation {
    /// Between the owner's folders.
    Move,
    Share,
    Unshare,
    Trash,
    Restore,
    Purge,
}

/// The note, active or in the trash, if the actor may see it there.
pub async fn find(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> Result<Note> {
    let note = notes::find(db, &actor.user.id, id).await?;
    note.filter(|note| note.info.deleted_at.is_none() || owns(actor, &note.info) || is_admin(actor))
        .ok_or(Error::NotFound)
}

/// A note in the trash can only be restored or purged; for anything else it does not exist.
pub async fn find_active(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> Result<Note> {
    let note = find(db, actor, id).await?;
    match note.info.deleted_at {
        None => Ok(note),
        Some(_) => Err(Error::NotFound),
    }
}

/// `note` must come from one of the functions above.
pub fn check(actor: &Actor, note: &NoteInfo, operation: Operation) -> Result<()> {
    use Operation::*;
    let allowed = match operation {
        Move | Share | Purge => owns(actor, note),
        Unshare | Trash | Restore => owns(actor, note) || is_admin(actor),
    };
    allowed.then_some(()).ok_or(Error::Forbidden)
}

pub fn owns(actor: &Actor, note: &NoteInfo) -> bool {
    note.owner_id == actor.user.id
}

pub fn is_admin(actor: &Actor) -> bool {
    actor.user.role == Role::Admin
}

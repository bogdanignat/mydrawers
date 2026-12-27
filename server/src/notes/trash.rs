//! Deleted notes. They can be seen by their owner and, if shared, by admins.

use sqlx::SqlitePool;

use super::{
    Error, Result,
    access::{self, Operation},
    model::{Actor, Note, NoteInfo},
    repository::{lists, notes},
    service::finish,
};
use crate::actor::begin_write;

const NOT_IN_TRASH: Error = Error::Invalid("This note is not in the trash.");

/// The last deleted first.
pub async fn list(db: &SqlitePool, actor: &Actor) -> Result<Vec<NoteInfo>> {
    Ok(lists::trashed(db, &actor.user.id, access::is_admin(actor)).await?)
}

/// Moves a note to the trash.
pub async fn put(db: &SqlitePool, actor: &Actor, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let note = access::find_active(&mut *tx, &actor, id).await?;
    access::check(&actor, &note.info, Operation::Trash)?;
    notes::set_deleted_by(&mut *tx, id, Some(&actor.user.id)).await?;
    notes::bump_version(&mut *tx, id, &actor).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn restore(db: &SqlitePool, actor: &Actor, id: &str) -> Result<Note> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let note = access::find(&mut *tx, &actor, id).await?;
    access::check(&actor, &note.info, Operation::Restore)?;
    if note.info.deleted_at.is_none() {
        return Err(NOT_IN_TRASH);
    }
    notes::set_deleted_by(&mut *tx, id, None).await?;
    finish(tx, &actor, note, true).await
}

/// Deletes a note in the trash forever, with its revisions.
pub async fn purge(db: &SqlitePool, actor: &Actor, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let note = access::find(&mut *tx, &actor, id).await?;
    access::check(&actor, &note.info, Operation::Purge)?;
    if note.info.deleted_at.is_none() {
        return Err(NOT_IN_TRASH);
    }
    notes::delete(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(())
}

/// Purges the actor's own notes. Returns how many there were.
pub async fn empty(db: &SqlitePool, actor: &Actor) -> Result<u64> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let deleted = notes::delete_trashed(&mut *tx, &actor.user.id).await?;
    tx.commit().await?;
    Ok(deleted)
}

//! The only place that decides what an actor may do with a memory.
//! Whoever sees a memory may also change its topic and text.

use sqlx::SqliteExecutor;

use super::{
    Error, Result,
    model::{Actor, Memory, Visibility},
    repository,
};
use crate::repo::users::Role;

#[derive(Debug, Clone, Copy)]
pub enum Operation {
    Unshare,
    Delete,
    ReadHistory,
}

/// The current version of the memory, if the actor may see it. Not even an admin sees the private ones of others.
pub async fn find(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> Result<Memory> {
    let memory = repository::find(db, &actor.user.id, id).await?;
    memory.ok_or(Error::NotFound)
}

/// `memory` must come from the function above.
pub fn check(actor: &Actor, memory: &Memory, operation: Operation) -> Result<()> {
    let owns = memory.owner_id == actor.user.id;
    let is_admin = actor.user.role == Role::Admin;
    let allowed = match (operation, memory.visibility) {
        // Also for shared ones: the old versions are for the owner only.
        (Operation::ReadHistory, _) | (Operation::Delete, Visibility::Private) => owns,
        // Not the owner: what is shared belongs to the family, and he could hide it, then delete it.
        (Operation::Unshare, _) | (Operation::Delete, Visibility::Shared) => is_admin,
    };
    allowed.then_some(()).ok_or(Error::Forbidden)
}

/// The current version is told only to actors who can see the memory, so `memory` must come from
/// `find`.
pub fn check_version(memory: &Memory, expected_version: i64) -> Result<()> {
    match memory.version {
        version if version == expected_version => Ok(()),
        current_version => Err(Error::Conflict { current_version }),
    }
}

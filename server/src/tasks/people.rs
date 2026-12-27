//! What a user can read about the others and about himself.

use sqlx::SqlitePool;

use super::{
    Result,
    model::{Actor, Person, Profile},
    schedule,
};
use crate::{actor::begin_write, repo::members};

/// The active users, among whom a shared list is shared.
pub async fn members(db: &SqlitePool) -> Result<Vec<Person>> {
    Ok(members::active_people(db).await?)
}

pub async fn profile(db: &SqlitePool, actor: &Actor) -> Result<Profile> {
    Ok(Profile {
        id: actor.user.id.clone(),
        name: actor.user.name.clone(),
        timezone: members::timezone(db, &actor.user.id).await?,
    })
}

/// Tasks that already have a time keep the time zone they were set in.
pub async fn set_timezone(db: &SqlitePool, actor: &Actor, timezone: &str) -> Result<Profile> {
    let timezone = schedule::timezone(timezone)?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    members::set_timezone(&mut *tx, &actor.user.id, timezone).await?;
    tx.commit().await?;
    Ok(Profile {
        id: actor.user.id,
        name: actor.user.name,
        timezone: Some(timezone.to_owned()),
    })
}

//! With whom a private drawer can be shared, besides sharing it with everyone.

use std::collections::HashSet;

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Result, invalid,
    model::{Drawer, Members, Person, Visibility},
};
use crate::repo::members::active_people;

const MAX_MEMBERS: usize = 50;

/// The active users, among whom the owner of a drawer can choose.
pub async fn people(db: &SqlitePool) -> Result<Vec<Person>> {
    Ok(active_people(db).await?)
}

/// The users with these ids, if `drawer`, as it will be, can be shared with exactly them.
pub(super) async fn choose(
    tx: &mut SqliteConnection,
    drawer: &Drawer,
    ids: &[String],
) -> Result<Members> {
    if ids.is_empty() {
        return Ok(Members::default());
    }
    if drawer.visibility == Visibility::Shared {
        return Err(invalid(
            "A `shared` drawer is already shared with everyone, so `member_ids` must be empty. To \
             share it only with some members, make it `private` in the same call.",
        ));
    }
    if ids.len() > MAX_MEMBERS {
        return Err(invalid("`member_ids` can have at most 50 members."));
    }
    let unique: HashSet<_> = ids.iter().collect();
    if unique.len() < ids.len() {
        return Err(invalid("`member_ids` has the same member twice."));
    }
    if unique.contains(&drawer.owner_id) {
        return Err(invalid(
            "The owner always sees his drawer, so leave him out of `member_ids`.",
        ));
    }
    let mut chosen = active_people(tx).await?;
    chosen.retain(|person| unique.contains(&person.id));
    if chosen.len() < unique.len() {
        return Err(invalid("`member_ids` has an id that no active member has."));
    }
    Ok(Members(chosen))
}

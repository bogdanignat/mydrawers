//! Creating, reading and changing drawers. Every change raises the drawer's version.

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Result,
    access::{self, Operation},
    invalid, members,
    model::{Actor, Drawer, DrawerUpdate, Members, ViewSpec, Visibility},
    repository::{drawers, members as member_rows, revisions},
};
use crate::{
    actor::{begin_write, line},
    db::now,
};

const MAX_DRAWERS_PER_OWNER: i64 = 50;

pub async fn create(
    db: &SqlitePool,
    actor: &Actor,
    name: &str,
    visibility: Visibility,
    view_spec: ViewSpec,
) -> Result<Drawer> {
    let name = valid_name(name)?;
    let view_spec = view_spec.validated()?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let id = drawers::insert(&mut *tx, &actor, &name, visibility, &view_spec).await?;
    check_limit(&mut tx, &actor.user.id).await?;
    let created = access::find_drawer(&mut *tx, &actor, &id).await?;
    tx.commit().await?;
    Ok(created)
}

/// The oldest first.
pub async fn list(db: &SqlitePool, actor: &Actor) -> Result<Vec<Drawer>> {
    Ok(drawers::visible(db, &actor.user.id).await?)
}

pub async fn read(db: &SqlitePool, actor: &Actor, id: &str) -> Result<Drawer> {
    access::find_drawer(db, actor, id).await
}

/// Refused if the drawer is no longer at `expected_version`. Returns only the new version, because
/// an admin can no longer see the drawer of someone else that he made private.
pub async fn update(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    expected_version: i64,
    update: DrawerUpdate,
) -> Result<i64> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let old = access::find_drawer(&mut *tx, &actor, id).await?;
    let mut new = old.clone();
    if let Some(name) = update.name {
        access::check(&actor, &old, Operation::Rename)?;
        new.name = valid_name(&name)?;
    }
    if let Some(view_spec) = update.view_spec {
        access::check(&actor, &old, Operation::SetView)?;
        new.view_spec = view_spec.validated()?;
    }
    if let Some(visibility) = update.visibility {
        let operation = match visibility {
            Visibility::Private => Operation::Unshare,
            Visibility::Shared => Operation::Share,
        };
        access::check(&actor, &old, operation)?;
        new.visibility = visibility;
    }
    if new.visibility == Visibility::Shared {
        // They must not come back when the drawer is private again.
        new.members = Members::default();
    }
    if let Some(ids) = update.member_ids {
        access::check(&actor, &old, Operation::SetMembers)?;
        new.members = members::choose(&mut tx, &new, &ids).await?;
    }
    access::check_version("drawer", old.version, expected_version)?;
    let same_look = new.name == old.name && new.view_spec == old.view_spec;
    let same_members = new.members == old.members;
    let same_access = same_members && new.visibility == old.visibility;
    if same_look && same_access {
        return Ok(old.version);
    }
    if !same_access {
        // Even if the clock was set back, never earlier than before or than what was already replaced.
        let latest = revisions::latest_in_drawer(&mut *tx, id)
            .await?
            .unwrap_or(0);
        new.history_from = old.history_from.max(now()).max(latest);
    }
    let version = drawers::update(&mut *tx, &actor, &new).await?;
    if !same_members {
        member_rows::replace(&mut tx, id, &new.members.0).await?;
    }
    tx.commit().await?;
    Ok(version)
}

fn valid_name(raw: &str) -> Result<String> {
    line(raw, 60).ok_or_else(|| {
        invalid("The drawer name must have between 1 and 60 characters, on one line.")
    })
}

/// Call it after the change that adds a drawer.
async fn check_limit(tx: &mut SqliteConnection, owner_id: &str) -> Result<()> {
    match drawers::count(tx, owner_id).await? {
        ..=MAX_DRAWERS_PER_OWNER => Ok(()),
        _ => Err(invalid(
            "A user can have at most 50 drawers, with those in the trash. Only he can delete those \
             forever, in the web app.",
        )),
    }
}

//! Creating, reading, sharing and archiving lists. Every change raises the list's version.

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Error, Result,
    access::{self, Operation},
    inbox::events,
    input,
    model::{Actor, List, ListKind, ListUpdate, TaskUpdate, Visibility},
    repository::{changes, lists},
    service,
};
use crate::{actor::begin_write, db::now};

const MAX_ACTIVE: i64 = 100;

/// `items` are the titles of its first tasks.
pub async fn create(
    db: &SqlitePool,
    actor: &Actor,
    name: &str,
    visibility: Visibility,
    kind: ListKind,
    items: Vec<String>,
) -> Result<List> {
    let name = input::list_name(name)?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let id = lists::insert(&mut *tx, &actor, &name, visibility, kind).await?;
    check_limit(&mut tx, &actor.user.id).await?;
    if !items.is_empty() {
        let list = access::find_list(&mut *tx, &actor, &id).await?;
        let items = items.into_iter().map(|title| TaskUpdate {
            title: Some(title),
            ..TaskUpdate::default()
        });
        service::add(&mut tx, &actor, &list, items.collect(), "items").await?;
    }
    let created = access::find_list(&mut *tx, &actor, &id).await?;
    if visibility == Visibility::Shared {
        events::list_shared(&mut tx, &actor, &created).await?;
    }
    tx.commit().await?;
    Ok(created)
}

/// The oldest first.
pub async fn list(db: &SqlitePool, actor: &Actor, with_archived: bool) -> Result<Vec<List>> {
    Ok(lists::visible(db, &actor.user.id, with_archived).await?)
}

pub async fn update(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    expected_version: i64,
    update: ListUpdate,
) -> Result<List> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let old = access::find_list(&mut *tx, &actor, id).await?;
    let mut new = old.clone();
    if let Some(name) = update.name {
        access::check(&actor, &old, Operation::Rename)?;
        new.name = input::list_name(&name)?;
    }
    if let Some(kind) = update.kind {
        access::check(&actor, &old, Operation::Rename)?;
        new.kind = kind;
    }
    if let Some(archived) = update.archived {
        access::check(&actor, &old, Operation::Archive)?;
        new.archived_at = archived.then(|| old.archived_at.unwrap_or_else(now));
    }
    access::check_version("list", old.version, expected_version)?;
    if new.name == old.name && new.kind == old.kind && new.archived_at == old.archived_at {
        return Ok(old);
    }
    lists::save(&mut *tx, &actor, &new).await?;
    let unarchived = old.archived_at.is_some() && new.archived_at.is_none();
    // Not for an admin, who would learn how many private lists the owner has.
    if unarchived && old.owner_id == actor.user.id {
        check_limit(&mut tx, &old.owner_id).await?;
    }
    let list = access::find_list(&mut *tx, &actor, id).await?;
    tx.commit().await?;
    Ok(list)
}

/// Returns only the new version, because an admin can no longer see the list that he made private.
pub async fn set_visibility(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    expected_version: i64,
    visibility: Visibility,
) -> Result<i64> {
    let operation = match visibility {
        Visibility::Private => Operation::Unshare,
        Visibility::Shared => Operation::Share,
    };
    let (mut tx, actor) = begin_write(db, actor).await?;
    let list = access::find_list(&mut *tx, &actor, id).await?;
    access::check(&actor, &list, operation)?;
    access::check_version("list", list.version, expected_version)?;
    if list.visibility == visibility {
        return Ok(list.version);
    }
    let list = List { visibility, ..list };
    let version = lists::save(&mut *tx, &actor, &list).await?;
    match visibility {
        Visibility::Shared => events::list_shared(&mut tx, &actor, &list).await?,
        Visibility::Private => {
            changes::unassign_others(&mut *tx, &actor, &list).await?;
            events::list_unshared(&mut tx, &list).await?;
        }
    }
    tx.commit().await?;
    Ok(version)
}

/// Call it after the change that adds an active list.
async fn check_limit(tx: &mut SqliteConnection, owner_id: &str) -> Result<()> {
    match lists::count_active(tx, owner_id).await? {
        ..=MAX_ACTIVE => Ok(()),
        _ => Err(Error::Invalid(
            "A user can have at most 100 active lists. Archive one that is no longer needed.",
        )),
    }
}

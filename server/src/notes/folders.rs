//! Personal folders: everyone sees and changes only his own.

use std::collections::HashMap;

use sqlx::{SqliteExecutor, SqlitePool};

use super::{
    Error, Result, input,
    model::{Actor, Folder},
    repository::folders,
};
use crate::actor::begin_write;

const MAX_DEPTH: usize = 8;
const TOO_DEEP: Error = Error::Invalid("Folders can be nested at most 8 levels deep.");

pub async fn list(db: &SqlitePool, actor: &Actor) -> Result<Vec<Folder>> {
    Ok(folders::list(db, &actor.user.id).await?)
}

/// How many notes are directly in each folder of the actor, by its id. Folders without notes are missing.
pub async fn note_counts(db: &SqlitePool, actor: &Actor) -> Result<HashMap<String, i64>> {
    let counts = folders::note_counts(db, &actor.user.id).await?;
    Ok(counts.into_iter().collect())
}

pub async fn create(
    db: &SqlitePool,
    actor: &Actor,
    parent_id: Option<&str>,
    name: &str,
) -> Result<Folder> {
    let name = input::folder_name(name)?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    if let Some(parent_id) = parent_id {
        let parent = find(&mut *tx, &actor, parent_id).await?;
        let all = folders::list(&mut *tx, &actor.user.id).await?;
        if path(&all, &parent).len() >= MAX_DEPTH {
            return Err(TOO_DEEP);
        }
    }
    let created = folders::insert(&mut *tx, &actor.user.id, parent_id, &name).await;
    let folder = created.map_err(name_taken)?;
    tx.commit().await?;
    Ok(folder)
}

pub async fn rename(db: &SqlitePool, actor: &Actor, id: &str, name: &str) -> Result<Folder> {
    let name = input::folder_name(name)?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let folder = find(&mut *tx, &actor, id).await?;
    let parent_id = folder.parent_id.as_deref();
    let renamed = folders::update(&mut *tx, &actor.user.id, id, parent_id, &name).await;
    let folder = renamed.map_err(name_taken)?;
    tx.commit().await?;
    Ok(folder)
}

/// Moves a folder with everything in it, under `parent_id` or to the top level.
pub async fn move_to(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    parent_id: Option<&str>,
) -> Result<Folder> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let folder = find(&mut *tx, &actor, id).await?;
    if let Some(parent_id) = parent_id {
        let parent = find(&mut *tx, &actor, parent_id).await?;
        let all = folders::list(&mut *tx, &actor.user.id).await?;
        let parents = path(&all, &parent);
        if parents.iter().any(|parent| parent.id == id) {
            return Err(Error::Invalid("A folder cannot be moved into itself."));
        }
        if parents.len() + height(&all, id) > MAX_DEPTH {
            return Err(TOO_DEEP);
        }
    }
    let moved = folders::update(&mut *tx, &actor.user.id, id, parent_id, &folder.name).await;
    let folder = moved.map_err(name_taken)?;
    tx.commit().await?;
    Ok(folder)
}

/// Notes in the trash do not keep a folder from being deleted; they remain without one.
pub async fn delete(db: &SqlitePool, actor: &Actor, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    find(&mut *tx, &actor, id).await?;
    if !folders::is_empty(&mut *tx, id).await? {
        return Err(Error::Invalid("Only an empty folder can be deleted."));
    }
    folders::delete(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn find(db: impl SqliteExecutor<'_>, actor: &Actor, id: &str) -> Result<Folder> {
    let folder = folders::find(db, &actor.user.id, id).await?;
    folder.ok_or(Error::NotFound)
}

/// From the folder itself up to its top level parent.
pub(super) fn path<'a>(all: &'a [Folder], folder: &'a Folder) -> Vec<&'a Folder> {
    let parent = |child: &&Folder| {
        let parent_id = child.parent_id.as_ref()?;
        all.iter().find(|folder| folder.id == *parent_id)
    };
    std::iter::successors(Some(folder), parent).collect()
}

/// How many levels a folder takes together with its subfolders.
fn height(all: &[Folder], id: &str) -> usize {
    let levels = all.iter().filter_map(|folder| {
        let position = path(all, folder)
            .iter()
            .position(|parent| parent.id == id)?;
        Some(position + 1)
    });
    levels.max().unwrap_or(1)
}

fn name_taken(error: sqlx::Error) -> Error {
    match error.as_database_error() {
        Some(database) if database.is_unique_violation() => {
            Error::Invalid("There is already a folder with this name here.")
        }
        _ => error.into(),
    }
}

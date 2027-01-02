//! Folders in a drawer. Whoever sees the drawer may also add, change and delete them. They do not raise the
//! version of the drawer.

use std::{collections::HashMap, iter};

use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

use super::{
    Error, Result, access, invalid,
    model::{Actor, Folder},
    repository::folders,
};
use crate::actor::{begin_write, line};

const MAX_DEPTH: usize = 8;
const MAX_FOLDERS_PER_DRAWER: i64 = 200;

/// By name.
pub async fn list(db: &SqlitePool, actor: &Actor, drawer_id: &str) -> Result<Vec<Folder>> {
    // One transaction, so the drawer cannot become private between the queries.
    let mut tx = db.begin().await?;
    access::find_drawer(&mut *tx, actor, drawer_id).await?;
    Ok(folders::list(&mut *tx, drawer_id).await?)
}

/// How many items are directly in each folder, by its id, without those in the trash. Folders without
/// items are missing.
pub async fn item_counts(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
) -> Result<HashMap<String, i64>> {
    let mut tx = db.begin().await?;
    access::find_drawer(&mut *tx, actor, drawer_id).await?;
    let counts = folders::item_counts(&mut *tx, drawer_id).await?;
    Ok(counts.into_iter().collect())
}

pub async fn create(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    parent_id: Option<&str>,
    name: &str,
) -> Result<Folder> {
    let name = valid_name(name)?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    access::find_drawer(&mut *tx, &actor, drawer_id).await?;
    if let Some(parent_id) = parent_id {
        check_parent(&mut tx, drawer_id, parent_id, None).await?;
    }
    let created = folders::insert(&mut *tx, drawer_id, parent_id, &name).await;
    let folder = created.map_err(name_taken)?;
    if folders::count(&mut *tx, drawer_id).await? > MAX_FOLDERS_PER_DRAWER {
        return Err(invalid("A drawer can have at most 200 folders."));
    }
    tx.commit().await?;
    Ok(folder)
}

pub async fn rename(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
    name: &str,
) -> Result<Folder> {
    update(db, actor, drawer_id, id, Some(name), None).await
}

/// Moves a folder with everything in it, under `parent_id` or to the top level.
pub async fn move_to(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
    parent_id: Option<&str>,
) -> Result<Folder> {
    update(db, actor, drawer_id, id, None, Some(parent_id)).await
}

/// Renames a folder, moves it, or both at once. What is `None` stays as it is; `Some(None)` moves it to the
/// top level.
pub async fn update(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
    name: Option<&str>,
    parent_id: Option<Option<&str>>,
) -> Result<Folder> {
    if name.is_none() && parent_id.is_none() {
        return Err(invalid("Send a new name or a new parent for the folder."));
    }
    let name = name.map(valid_name).transpose()?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    access::find_drawer(&mut *tx, &actor, drawer_id).await?;
    let mut folder = find_in(&mut *tx, drawer_id, id).await?;
    if let Some(parent_id) = parent_id {
        if let Some(parent_id) = parent_id {
            check_parent(&mut tx, drawer_id, parent_id, Some(id)).await?;
        }
        folder.parent_id = parent_id.map(str::to_owned);
    }
    folder.name = name.unwrap_or(folder.name);
    let updated = folders::update(&mut *tx, &folder).await;
    let folder = updated.map_err(name_taken)?;
    tx.commit().await?;
    Ok(folder)
}

/// Items in the trash do not keep a folder from being deleted; they remain without one.
pub async fn delete(db: &SqlitePool, actor: &Actor, drawer_id: &str, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    access::find_drawer(&mut *tx, &actor, drawer_id).await?;
    find_in(&mut *tx, drawer_id, id).await?;
    if !folders::is_empty(&mut *tx, id).await? {
        return Err(invalid("Only an empty folder can be deleted."));
    }
    folders::delete(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(())
}

/// The folder, if it is in this drawer, which must come from `access::find_drawer`.
pub(super) async fn find_in(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    id: &str,
) -> Result<Folder> {
    let folder = folders::find(db, drawer_id, id).await?;
    folder.ok_or(Error::NotFound("folder"))
}

/// The folder itself, then all those inside it, on any level. `all` are those of its drawer.
pub fn descendant_ids(all: &[Folder], root_id: &str) -> Vec<String> {
    let inside = all
        .iter()
        .filter(|folder| folder.id != root_id && levels_below(all, folder, root_id).is_some());
    iter::once(root_id.to_owned())
        .chain(inside.map(|folder| folder.id.clone()))
        .collect()
}

/// The names from the top level down to `folder`, such as `Receipts / 2026`. `all` are those of its drawer.
pub fn full_path(all: &[Folder], folder: &Folder) -> String {
    let mut names: Vec<_> = path(all, folder).map(|one| one.name.as_str()).collect();
    names.reverse();
    names.join(" / ")
}

/// Whether `moved`, with everything in it, can be under this parent. Without it, whether a new folder can.
async fn check_parent(
    tx: &mut SqliteConnection,
    drawer_id: &str,
    parent_id: &str,
    moved: Option<&str>,
) -> Result<()> {
    let parent = find_in(&mut *tx, drawer_id, parent_id).await?;
    let all = folders::list(tx, drawer_id).await?;
    if moved.is_some_and(|id| levels_below(&all, &parent, id).is_some()) {
        return Err(invalid("A folder cannot be moved into itself."));
    }
    let levels = moved.map_or(1, |id| height(&all, id));
    if path(&all, &parent).count() + levels > MAX_DEPTH {
        return Err(invalid("Folders can be nested at most 8 levels deep."));
    }
    Ok(())
}

/// From the folder itself up to its top level parent.
fn path<'a>(all: &'a [Folder], folder: &'a Folder) -> impl Iterator<Item = &'a Folder> {
    iter::successors(Some(folder), |child| {
        let parent_id = child.parent_id.as_ref()?;
        all.iter().find(|folder| folder.id == *parent_id)
    })
}

/// How far `folder` is under the one with this id: 0 for itself, nothing if it is not inside it.
fn levels_below(all: &[Folder], folder: &Folder, id: &str) -> Option<usize> {
    path(all, folder).position(|parent| parent.id == id)
}

/// How many levels a folder takes together with its subfolders.
fn height(all: &[Folder], id: &str) -> usize {
    let deepest = all.iter().filter_map(|one| levels_below(all, one, id));
    deepest.max().unwrap_or(0) + 1
}

fn valid_name(raw: &str) -> Result<String> {
    line(raw, 100).ok_or_else(|| {
        invalid("The folder name must have between 1 and 100 characters, on one line.")
    })
}

fn name_taken(error: sqlx::Error) -> Error {
    match error.as_database_error() {
        Some(database) if database.is_unique_violation() => {
            invalid("There is already a folder with this name here.")
        }
        _ => error.into(),
    }
}

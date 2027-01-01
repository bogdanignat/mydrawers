//! The files of items. What is known about them is in the database, their content in the storage.

pub mod links;
pub mod text;
mod upload;
mod via;

use std::{collections::HashMap, sync::Arc, time::Duration};

use anyhow::{Context, ensure};
use sqlx::{SqliteConnection, SqlitePool};
use tokio::{sync::Semaphore, time::timeout};

use super::{
    Error, FileError, Result, access,
    model::{Actor, DrawerFile},
    repository::{file_texts, files},
};
use crate::{
    actor::begin_write,
    db::now,
    storage::{self, Storage},
};
pub use upload::{NewFile, upload, upload_to_new_items};
pub use via::Via;

const MAX_FILE_BYTES: usize = 25 * 1024 * 1024;
/// Of the files from apps, each in memory until it is stored.
const FROM_APPS_AT_ONCE: usize = 4;
/// Of the forms with files from browsers, each in memory until its files are stored.
const FROM_BROWSERS_AT_ONCE: usize = 4;
/// Of the files for browsers, each in memory until it is sent.
const TO_BROWSERS_AT_ONCE: usize = 12;
/// No upload takes so many seconds.
const ABANDONED_AFTER: i64 = 60 * 60;
const SWEEP_LIMIT: u32 = 20;
/// How long a request may wait for `sweep_all`.
const BRIEF_SWEEP: Duration = Duration::from_secs(5);

/// For all apps together, however their files come: they are all in the same memory.
pub fn slots_for_apps() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(FROM_APPS_AT_ONCE))
}

/// For all browsers together. Apart from those for apps, so that neither can keep the other out.
#[derive(Clone)]
pub struct BrowserSlots {
    pub uploads: Arc<Semaphore>,
    pub downloads: Arc<Semaphore>,
}

pub fn slots_for_browsers() -> BrowserSlots {
    BrowserSlots {
        uploads: Arc::new(Semaphore::new(FROM_BROWSERS_AT_ONCE)),
        downloads: Arc::new(Semaphore::new(TO_BROWSERS_AT_ONCE)),
    }
}

/// The file, if the actor may see its drawer.
pub async fn find(db: &SqlitePool, actor: &Actor, id: &str) -> Result<DrawerFile> {
    let file = files::find(db, &actor.user.id, id).await?;
    file.ok_or(Error::NotFound("file"))
}

/// `file` must come from the function above.
pub async fn content(storage: &Storage, file: &DrawerFile) -> Result<Vec<u8>, FileError> {
    let content = storage.get(&key(&file.id), MAX_FILE_BYTES).await;
    let content = content.map_err(unavailable)?;
    Ok(content.ok_or(Error::NotFound("file"))?)
}

/// Any file, whole or not at all. Checks nobody's rights: only for whoever runs the server.
pub async fn content_for_operator(
    db: &SqlitePool,
    storage: &Storage,
    id: &str,
) -> anyhow::Result<Vec<u8>> {
    let size = files::stored_size(db, id).await?;
    let size = size.with_context(|| format!("no stored file has the id {id}"))?;
    let content = storage.get(&key(id), MAX_FILE_BYTES).await?;
    let content = content.with_context(|| format!("the storage does not have the file {id}"))?;
    let found = content.len();
    ensure!(
        found as i64 == size,
        "the file {id} has {found} bytes in the storage instead of {size}"
    );
    Ok(content)
}

/// The oldest first.
pub async fn list_for_item(
    db: &SqlitePool,
    actor: &Actor,
    item_id: &str,
) -> Result<Vec<DrawerFile>> {
    Ok(files::of_items(db, &actor.user.id, &[item_id]).await?)
}

/// Those of each item, by its id, without the items that have none. The oldest first.
pub async fn list_for_items(
    db: &SqlitePool,
    actor: &Actor,
    item_ids: &[&str],
) -> Result<HashMap<String, Vec<DrawerFile>>> {
    let mut by_item: HashMap<_, Vec<_>> = HashMap::new();
    for file in files::of_items(db, &actor.user.id, item_ids).await? {
        by_item.entry(file.item_id.clone()).or_default().push(file);
    }
    Ok(by_item)
}

/// The file, if the actor may see it and it is on this item of this drawer.
async fn find_in(
    tx: &mut SqliteConnection,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    id: &str,
) -> Result<DrawerFile> {
    access::find_item_in(&mut *tx, actor, drawer_id, item_id).await?;
    let file = files::find(tx, &actor.user.id, id).await?;
    let file = file.filter(|file| file.item_id == item_id);
    file.ok_or(Error::NotFound("file"))
}

/// For good, with its text. Without a storage, its content is deleted when there is one again.
pub async fn delete(
    db: &SqlitePool,
    storage: Option<&Storage>,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    id: &str,
) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    find_in(&mut tx, &actor, drawer_id, item_id, id).await?;
    files::detach(&mut *tx, id).await?;
    // Not left for `sweep`, which may never come.
    file_texts::delete(&mut *tx, id).await?;
    tx.commit().await?;
    if let Some(storage) = storage {
        // If this fails, `sweep` does it later.
        let _ = remove(db, storage, id).await;
    }
    Ok(())
}

/// Deletes the next files that belong to nothing. Safe to repeat, and never fails: what cannot be
/// deleted now stays for the next time. Returns how many were deleted.
pub async fn sweep(db: &SqlitePool, storage: &Storage) -> usize {
    let abandoned = files::abandoned(db, now() - ABANDONED_AFTER, SWEEP_LIMIT).await;
    let ids = abandoned.unwrap_or_else(|error| {
        tracing::warn!(%error, "cannot find the files to delete");
        Vec::new()
    });
    let mut removed = 0;
    for id in ids {
        match remove(db, storage, &id).await {
            Ok(true) => removed += 1,
            // Waiting for it again would only take longer.
            Err(storage::Error::Unreachable) => break,
            // One file that cannot be deleted must not keep the others.
            Ok(false) | Err(_) => {}
        }
    }
    removed
}

/// Everything that `sweep` can delete now. Without a storage, it is deleted when there is one again.
pub async fn sweep_all(db: &SqlitePool, storage: Option<&Storage>) {
    let Some(storage) = storage else { return };
    while sweep(db, storage).await > 0 {}
}

/// `sweep_all` for a request, which must not wait long for a slow storage. Call it after deleting items
/// or drawers for good, whose files are still in the storage. What is left stays for the next sweep.
pub async fn sweep_briefly(db: &SqlitePool, storage: Option<&Storage>) {
    if timeout(BRIEF_SWEEP, sweep_all(db, storage)).await.is_err() {
        tracing::warn!("the storage is slow, the other files are deleted later");
    }
}

/// First the content, so that it cannot stay behind without anyone knowing. Returns whether it is
/// also forgotten here.
async fn remove(db: &SqlitePool, storage: &Storage, id: &str) -> Result<bool, storage::Error> {
    if let Err(error) = storage.delete(&key(id)).await {
        tracing::warn!(%error, id, "cannot delete a file from the storage");
        return Err(error);
    }
    let deleted = files::delete(db, id).await;
    if let Err(error) = &deleted {
        tracing::warn!(%error, id, "cannot forget a deleted file");
    }
    Ok(deleted.is_ok())
}

fn key(id: &str) -> String {
    format!("files/{id}")
}

fn unavailable(error: storage::Error) -> FileError {
    tracing::error!(%error, "the storage for files failed");
    FileError::StorageUnavailable
}

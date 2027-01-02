//! No transaction waits for the storage: a file is first written down, then stored, then confirmed.
//! `sweep` deletes what was left on the way.

use axum::body::Bytes;
use sqlx::{Sqlite, SqlitePool, Transaction};

use super::{MAX_FILE_BYTES, Via, key, sweep, unavailable};
use crate::{
    actor::{begin_write, line},
    db::now,
    drawers::{
        Error, FileError, Result, access, image_type, invalid, items,
        model::{Actor, DrawerFile, ItemUpdate},
        repository::{files, items as item_rows},
    },
    storage::Storage,
};

const MAX_FILES_PER_ITEM: i64 = 10;
const GB: i64 = 1024 * 1024 * 1024;
const MAX_BATCH_UPLOAD_FILES: usize = 20;
/// A little longer than the storage may take to answer. After it, a file that is still not stored no
/// longer counts for the limits.
const IN_FLIGHT_SECS: i64 = 120;
const MAX_NAME_CHARS: usize = 255;
const MAX_TITLE_CHARS: usize = 200;

pub struct NewFile {
    name: String,
    content: Bytes,
}

impl NewFile {
    pub fn new(raw_name: &str, content: Bytes) -> Self {
        let name = file_name(raw_name);
        Self { name, content }
    }

    /// For an item made from this file: its name without the extension.
    fn title(&self) -> String {
        let title = self.name.rsplit_once('.').map_or(&*self.name, |(it, _)| it);
        let title: String = title.chars().take(MAX_TITLE_CHARS).collect();
        line(&title, MAX_TITLE_CHARS).unwrap_or_else(|| "Untitled".to_owned())
    }

    fn check_size(&self) -> Result<(), FileError> {
        match self.content.len() {
            ..=MAX_FILE_BYTES => Ok(()),
            _ => Err(FileError::TooLarge),
        }
    }
}

/// Of a name from a browser or an app, keeps what comes after any folders.
pub fn file_name(raw_name: &str) -> String {
    let name = raw_name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.chars().filter(|character| !character.is_control());
    let name: String = name.take(MAX_NAME_CHARS).collect();
    match name.trim() {
        "" => "file".to_owned(),
        name => name.to_owned(),
    }
}

/// Returns the added file. Refused if `via` has ended, also while the file is stored.
pub async fn upload(
    db: &SqlitePool,
    storage: &Storage,
    actor: &Actor,
    via: Via<'_>,
    drawer_id: &str,
    item_id: &str,
    file: NewFile,
) -> Result<DrawerFile, FileError> {
    file.check_size()?;
    sweep(db, storage).await;
    store(db, storage, actor, via, drawer_id, item_id, file).await
}

/// Like `upload`, but adds an item for each file, in this folder or at the top level, and only for a user in
/// a browser. Stops at the first one that is refused; those before it stay.
pub async fn upload_to_new_items(
    db: &SqlitePool,
    storage: &Storage,
    actor: &Actor,
    session: Option<&str>,
    drawer_id: &str,
    folder_id: Option<&str>,
    files: Vec<NewFile>,
) -> Result<(), FileError> {
    if !(1..=MAX_BATCH_UPLOAD_FILES).contains(&files.len()) {
        return Err(invalid("Choose between 1 and 20 files.").into());
    }
    files.iter().try_for_each(NewFile::check_size)?;
    let via = Via::Browser(session);
    sweep(db, storage).await;
    for file in files {
        let new = ItemUpdate {
            title: Some(file.title()),
            ..ItemUpdate::default()
        };
        let new = vec![(new, folder_id.map(str::to_owned))];
        let mut created = items::create_with_folders(db, actor, drawer_id, new).await?;
        let item = created.remove(0);
        let stored = store(db, storage, actor, via, drawer_id, &item.id, file).await;
        // Nobody asked for an item without its file, unless it is already used. The service would refuse
        // to delete it if the actor has just lost his rights.
        if stored.is_err()
            && let Err(error) = item_rows::delete_untouched(db, &actor.user.id, &item.id).await
        {
            tracing::error!(%error, id = item.id, "cannot delete an item left without its file");
        }
        stored?;
    }
    Ok(())
}

async fn store(
    db: &SqlitePool,
    storage: &Storage,
    actor: &Actor,
    via: Via<'_>,
    drawer_id: &str,
    item_id: &str,
    file: NewFile,
) -> Result<DrawerFile, FileError> {
    let id = reserve(db, storage.quota_gb, actor, via, drawer_id, item_id, &file).await?;
    let stored = storage.put(&key(&id), file.content.into()).await;
    stored.map_err(unavailable)?;
    let confirmed = confirm(db, actor, via, drawer_id, item_id, &id).await;
    if confirmed.is_err() {
        // If this fails too, `sweep` does it later.
        let _ = storage.delete(&key(&id)).await;
    }
    Ok(confirmed?)
}

/// `begin_write`, also refused if the actor can no longer come this way.
async fn begin(
    db: &SqlitePool,
    actor: &Actor,
    via: Via<'_>,
) -> Result<(Transaction<'static, Sqlite>, Actor)> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    match via.is_still_allowed(&mut tx, &actor.user.id).await? {
        true => Ok((tx, actor)),
        false => Err(Error::Forbidden),
    }
}

/// Writes down a file whose content comes next. Returns its id.
async fn reserve(
    db: &SqlitePool,
    quota_gb: i64,
    actor: &Actor,
    via: Via<'_>,
    drawer_id: &str,
    item_id: &str,
    file: &NewFile,
) -> Result<String> {
    let (mut tx, actor) = begin(db, actor, via).await?;
    access::find_item_in(&mut *tx, &actor, drawer_id, item_id).await?;
    let image_type = image_type::detect(&file.content);
    let (user_id, size) = (&actor.user.id, file.content.len() as i64);
    let id = files::insert(&mut *tx, user_id, item_id, &file.name, size, image_type).await?;
    let in_flight_since = now() - IN_FLIGHT_SECS;
    if files::count(&mut *tx, item_id, in_flight_since).await? > MAX_FILES_PER_ITEM {
        return Err(invalid("An item can have at most 10 files."));
    }
    let owner_id = access::find_drawer(&mut *tx, &actor, drawer_id)
        .await?
        .owner_id;
    if files::total_bytes(&mut *tx, &owner_id, in_flight_since).await? > quota_gb * GB {
        return Err(invalid(format!(
            "The files in all drawers of a user can have at most {quota_gb} GB together, with those \
             in the trash."
        )));
    }
    tx.commit().await?;
    Ok(id)
}

/// While the content was stored, the actor may have signed out, disconnected the app or lost his rights,
/// and the item may be gone or in the trash.
async fn confirm(
    db: &SqlitePool,
    actor: &Actor,
    via: Via<'_>,
    drawer_id: &str,
    item_id: &str,
    id: &str,
) -> Result<DrawerFile> {
    let (mut tx, actor) = begin(db, actor, via).await?;
    access::find_item_in(&mut *tx, &actor, drawer_id, item_id).await?;
    if !files::mark_stored(&mut *tx, id).await? {
        return Err(Error::NotFound("file"));
    }
    let file = files::find(&mut *tx, &actor.user.id, id).await?;
    let file = file.ok_or(Error::NotFound("file"))?;
    tx.commit().await?;
    Ok(file)
}

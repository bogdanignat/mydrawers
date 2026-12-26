//! Notes as Markdown files, for backups and for other apps.

use std::{
    collections::HashMap,
    io::{Cursor, Write},
};

use anyhow::Context;
use sqlx::SqlitePool;
use tokio::task::spawn_blocking;
use zip::{CompressionMethod, ZipWriter, result::ZipResult, write::SimpleFileOptions};

use super::{
    Error, Result, access,
    file_name::{self, Paths},
    folders::path,
    model::{Actor, Folder, Note},
    repository::{folders, lists},
};

const MAX_TOTAL_BYTES: i64 = 64 * 1024 * 1024;
const EXTENSION: &str = ".md";

#[derive(Debug)]
pub struct ExportedNote {
    /// Safe on any file system, but not escaped for an HTTP header.
    pub file_name: String,
    pub content_md: String,
}

pub async fn note(db: &SqlitePool, actor: &Actor, id: &str) -> Result<ExportedNote> {
    let note = access::find_active(db, actor, id).await?;
    Ok(ExportedNote {
        file_name: file_name::clean(&note.info.title, EXTENSION),
        content_md: note.content_md,
    })
}

/// A zip with all the notes the actor can see: his own in his folders, the others in `Shared/`.
pub async fn all(db: &SqlitePool, actor: &Actor) -> Result<Vec<u8>> {
    let user_id = actor.user.id.clone();
    let mut tx = db.begin().await?;
    if lists::content_bytes(&mut *tx, &user_id).await? > MAX_TOTAL_BYTES {
        return Err(Error::Invalid(
            "The notes have more than 64 MB together, too much for one export.",
        ));
    }
    let folders = folders::list(&mut *tx, &user_id).await?;
    let notes = lists::with_content(&mut *tx, &user_id).await?;
    // Compressing takes long; the connection is not needed for it.
    drop(tx);

    let archive = spawn_blocking(move || archive(&user_id, &folders, &notes)).await;
    let archive = archive.context("the export did not finish")?;
    Ok(archive.context("cannot write the zip archive")?)
}

fn archive(user_id: &str, folders: &[Folder], notes: &[Note]) -> ZipResult<Vec<u8>> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut paths = Paths::default();
    // Claimed first, so a folder of the user with the same name gets a number.
    let shared = paths.claim("", "Shared", "") + "/";

    let mut directories: HashMap<&str, String> = HashMap::new();
    let mut parents_first: Vec<_> = folders.iter().collect();
    parents_first.sort_by_cached_key(|folder| path(folders, folder).len());
    for folder in parents_first {
        let parent = folder.parent_id.as_deref();
        let parent = parent.map_or("", |id| directories[id].as_str());
        let directory = paths.claim(parent, &folder.name, "") + "/";
        zip.add_directory(directory.as_str(), options)?;
        directories.insert(&folder.id, directory);
    }

    for note in notes {
        let directory = match &note.info.folder_id {
            _ if note.info.owner_id != user_id => &shared,
            Some(id) => directories[id.as_str()].as_str(),
            None => "",
        };
        zip.start_file(paths.claim(directory, &note.info.title, EXTENSION), options)?;
        zip.write_all(note.content_md.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}

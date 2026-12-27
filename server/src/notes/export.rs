//! A note as a Markdown file, for other apps.

use sqlx::SqlitePool;

use super::{Result, access, file_name, model::Actor};

#[derive(Debug)]
pub struct ExportedNote {
    /// Safe on any file system, but not escaped for an HTTP header.
    pub file_name: String,
    pub content_md: String,
}

pub async fn note(db: &SqlitePool, actor: &Actor, id: &str) -> Result<ExportedNote> {
    let note = access::find_active(db, actor, id).await?;
    Ok(ExportedNote {
        file_name: file_name::clean(&note.info.title, ".md"),
        content_md: note.content_md,
    })
}

//! The Markdown text of a file. The server never looks inside a file: an app reads it and writes the text
//! here. Whoever sees the item may read and change the texts of its files. They do not raise its version.

use sqlx::SqlitePool;

use super::find_in;
use crate::{
    actor::begin_write,
    drawers::{
        Result, access, invalid,
        model::{Actor, DrawerFile, FileText},
        repository::file_texts,
    },
};

pub const MAX_PART_CHARS: usize = 100_000;
const MAX_FILE_TEXT_BYTES: usize = 256 * 1024;
const MAX_TOTAL_TEXT_BYTES_PER_OWNER: i64 = 64 * 1024 * 1024;

#[derive(Debug)]
pub struct FileTextPart {
    pub file: DrawerFile,
    /// The whole text, if the file has one.
    pub saved: Option<FileText>,
    /// Of the whole text.
    pub total_chars: usize,
    /// Where the next part starts, if the text continues after this one.
    pub next_offset: Option<usize>,
    /// Only this part.
    pub text: String,
}

pub struct TextChange<'a> {
    /// An empty one removes the text of the file.
    pub text: &'a str,
    /// Adds to the end of the text instead of replacing it.
    pub append: bool,
    /// Refused if the text has another number of characters now, such as when the same part is sent again.
    /// Required with `append`.
    pub expected_chars: Option<usize>,
}

/// The size of a text after it was changed. Zero if there is none.
#[derive(Debug, PartialEq, Eq)]
pub struct TextSize {
    pub chars: usize,
    pub bytes: usize,
}

/// At most `limit` characters, up to `MAX_PART_CHARS`, after the first `offset`.
pub async fn read(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    file_id: &str,
    offset: usize,
    limit: usize,
) -> Result<FileTextPart> {
    let limit = limit.clamp(1, MAX_PART_CHARS);
    // One transaction, so the drawer cannot become private between the queries.
    let mut tx = db.begin().await?;
    let file = find_in(&mut tx, actor, drawer_id, item_id, file_id).await?;
    let saved = file_texts::find(&mut *tx, file_id).await?;
    let content = saved.as_ref().map_or("", |saved| &saved.content_md);
    let total_chars = content.chars().count();
    let end = offset.saturating_add(limit);
    let text = content.chars().skip(offset).take(limit).collect();
    Ok(FileTextPart {
        file,
        saved,
        total_chars,
        next_offset: (end < total_chars).then_some(end),
        text,
    })
}

pub async fn write(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    file_id: &str,
    change: TextChange<'_>,
) -> Result<TextSize> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    find_in(&mut tx, &actor, drawer_id, item_id, file_id).await?;
    let old = file_texts::find(&mut *tx, file_id).await?;
    let content = changed(old.map_or_else(String::new, |old| old.content_md), &change)?;
    if content.is_empty() {
        file_texts::delete(&mut *tx, file_id).await?;
    } else {
        file_texts::save(&mut *tx, &actor, item_id, file_id, &content).await?;
        let drawer = access::find_drawer(&mut *tx, &actor, drawer_id).await?;
        let total = file_texts::total_bytes(&mut *tx, &drawer.owner_id).await?;
        if total > MAX_TOTAL_TEXT_BYTES_PER_OWNER {
            return Err(invalid(
                "The texts of the files in all drawers of a user can have at most 64 MB together, with \
                 those in the trash.",
            ));
        }
    }
    tx.commit().await?;
    Ok(TextSize {
        chars: content.chars().count(),
        bytes: content.len(),
    })
}

/// `old` with the change, validated.
fn changed(old: String, change: &TextChange<'_>) -> Result<String> {
    let current = old.chars().count();
    match change.expected_chars {
        Some(expected) if expected != current => {
            return Err(invalid(format!(
                "The text of the file has {current} characters now, not {expected}. Nothing was changed."
            )));
        }
        None if change.append => {
            return Err(invalid(
                "Send expected_chars when appending, so that a part sent twice is not added twice.",
            ));
        }
        _ => {}
    }
    if change.append && change.text.is_empty() {
        return Err(invalid("There is no text to add."));
    }
    let content = match change.append {
        true => old + change.text,
        false => change.text.to_owned(),
    };
    match content.len() {
        ..=MAX_FILE_TEXT_BYTES => Ok(content),
        _ => Err(invalid("The text of a file can have at most 256 KB.")),
    }
}

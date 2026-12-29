//! Creating, reading and changing notes. Every change raises the note's version.

use sqlx::{Sqlite, SqliteConnection, SqlitePool, Transaction};

use super::{
    Error, Result,
    access::{self, Operation},
    cursor::Cursor,
    folders, input,
    model::{
        Actor, ContentUpdate, NewNote, Note, NoteFilter, NotePage, NoteUpdate, TagCount, Visibility,
    },
    repository::{lists, notes},
    revisions,
};
use crate::actor::begin_write;

pub(super) const MAX_PAGE: u32 = 100;

pub async fn create(db: &SqlitePool, actor: &Actor, note: NewNote) -> Result<Note> {
    let note = NewNote {
        title: input::title(&note.title)?,
        content_md: input::content(&note.content_md)?,
        tags: input::tags(&note.tags)?,
        ..note
    };
    let (mut tx, actor) = begin_write(db, actor).await?;
    if let Some(folder_id) = &note.folder_id {
        folders::find(&mut *tx, &actor, folder_id).await?;
    }
    let id = notes::insert(&mut *tx, &actor, &note).await?;
    notes::set_tags(&mut tx, &id, &note.tags).await?;
    let created = access::find_active(&mut *tx, &actor, &id).await?;
    tx.commit().await?;
    Ok(created)
}

pub async fn read(db: &SqlitePool, actor: &Actor, id: &str) -> Result<Note> {
    access::find_active(db, actor, id).await
}

/// The last changed first, at most `MAX_PAGE` on a page.
pub async fn list(
    db: &SqlitePool,
    actor: &Actor,
    mut filter: NoteFilter,
    cursor: Option<&Cursor>,
    limit: u32,
) -> Result<NotePage> {
    filter.tag = filter.tag.as_deref().map(input::tag).transpose()?;
    let limit = limit.clamp(1, MAX_PAGE);
    // One more than asked for, to know if there is another page.
    let mut notes = lists::active(db, &actor.user.id, &filter, cursor, limit + 1).await?;
    let more = notes.len() > limit as usize;
    notes.truncate(limit as usize);
    let next = notes.last().filter(|_| more).map(|last| Cursor {
        updated_at: last.updated_at,
        id: last.id.clone(),
    });
    Ok(NotePage { notes, next })
}

/// How many notes the actor can see, without the trash.
pub async fn count(db: &SqlitePool, actor: &Actor) -> Result<i64> {
    Ok(lists::count(db, &actor.user.id).await?)
}

/// The tags of the notes the actor can see, in alphabetical order.
pub async fn tags(db: &SqlitePool, actor: &Actor) -> Result<Vec<TagCount>> {
    Ok(lists::tags(db, &actor.user.id).await?)
}

/// Refused if the note is no longer at `expected_version`.
pub async fn update(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    expected_version: i64,
    update: NoteUpdate,
) -> Result<Note> {
    save(db, actor, id, expected_version, update, None).await
}

/// Like `update`, and in the same transaction moves the note, if there is a `folder_id`, as
/// `move_to` does.
pub async fn save(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    expected_version: i64,
    update: NoteUpdate,
    folder_id: Option<Option<&str>>,
) -> Result<Note> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let note = access::find_active(&mut *tx, &actor, id).await?;
    check_version(&note, expected_version)?;
    let title = match update.title {
        Some(title) => input::title(&title)?,
        None => note.info.title.clone(),
    };
    let content = match update.content {
        Some(update) => new_content(&note.content_md, update)?,
        None => note.content_md.clone(),
    };
    let mut changed = write_text(&mut tx, &actor, &note, &title, &content).await?;
    if let Some(tags) = update.tags {
        let tags = input::tags(&tags)?;
        if note.info.tags() != tags {
            notes::set_tags(&mut tx, id, &tags).await?;
            changed = true;
        }
    }
    if let Some(folder_id) = folder_id {
        changed |= set_folder(&mut tx, &actor, &note, folder_id).await?;
    }
    finish(tx, &actor, note, changed).await
}

/// Adds `text` at the end, on a new line. Needs no expected version: nothing can be overwritten.
pub async fn append(db: &SqlitePool, actor: &Actor, id: &str, text: &str) -> Result<Note> {
    let text = input::content(text)?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let note = access::find_active(&mut *tx, &actor, id).await?;
    let old = &note.content_md;
    let separator = match old.is_empty() || old.ends_with('\n') || text.is_empty() {
        true => "",
        false => "\n",
    };
    let content = input::content(&format!("{old}{separator}{text}"))?;
    let changed = write_text(&mut tx, &actor, &note, &note.info.title, &content).await?;
    finish(tx, &actor, note, changed).await
}

/// Returns nothing, because an admin can no longer see the note that he made private.
pub async fn set_visibility(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    visibility: Visibility,
) -> Result<()> {
    let operation = match visibility {
        Visibility::Private => Operation::Unshare,
        Visibility::Shared => Operation::Share,
    };
    let (mut tx, actor) = begin_write(db, actor).await?;
    let note = access::find_active(&mut *tx, &actor, id).await?;
    access::check(&actor, &note.info, operation)?;
    if note.info.visibility != visibility {
        notes::set_visibility(&mut *tx, id, visibility).await?;
        notes::bump_version(&mut *tx, id, &actor).await?;
        tx.commit().await?;
    }
    Ok(())
}

/// Into a folder of the owner, or out of all folders.
pub async fn move_to(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    folder_id: Option<&str>,
) -> Result<Note> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let note = access::find_active(&mut *tx, &actor, id).await?;
    let changed = set_folder(&mut tx, &actor, &note, folder_id).await?;
    finish(tx, &actor, note, changed).await
}

/// `false` if the note is already there.
async fn set_folder(
    tx: &mut SqliteConnection,
    actor: &Actor,
    note: &Note,
    folder_id: Option<&str>,
) -> Result<bool> {
    access::check(actor, &note.info, Operation::Move)?;
    if let Some(folder_id) = folder_id {
        folders::find(&mut *tx, actor, folder_id).await?;
    }
    let changed = note.info.folder_id.as_deref() != folder_id;
    if changed {
        notes::set_folder(tx, &note.info.id, folder_id).await?;
    }
    Ok(changed)
}

/// The current version is told only to actors who can see the note, so `note` must come from
/// `access`.
pub(super) fn check_version(note: &Note, expected_version: i64) -> Result<()> {
    match note.info.version {
        version if version == expected_version => Ok(()),
        current_version => Err(Error::Conflict { current_version }),
    }
}

/// `false` if there is nothing to write. Otherwise the replaced text becomes a revision.
async fn write_text(
    tx: &mut SqliteConnection,
    actor: &Actor,
    note: &Note,
    title: &str,
    content: &str,
) -> Result<bool> {
    if note.info.title == title && note.content_md == content {
        return Ok(false);
    }
    revisions::record(tx, actor, note).await?;
    notes::set_text(tx, &note.info.id, title, content).await?;
    Ok(true)
}

/// Commits the changes made to `note` as its next version and returns it as it is now.
pub(super) async fn finish(
    mut tx: Transaction<'_, Sqlite>,
    actor: &Actor,
    note: Note,
    changed: bool,
) -> Result<Note> {
    if !changed {
        return Ok(note);
    }
    notes::bump_version(&mut *tx, &note.info.id, actor).await?;
    let note = access::find_active(&mut *tx, actor, &note.info.id).await?;
    tx.commit().await?;
    Ok(note)
}

fn new_content(old: &str, update: ContentUpdate) -> Result<String> {
    match update {
        ContentUpdate::Whole(content) => input::content(&content),
        ContentUpdate::Replace { old_text, new_text } => {
            input::content(&input::replace_once(old, &old_text, &new_text)?)
        }
    }
}

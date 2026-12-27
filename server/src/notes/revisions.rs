//! The texts a note had before.

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Error, Result, access,
    model::{Actor, Note, RevisionInfo, RevisionText},
    repository::{notes, revisions},
    service::{check_version, finish},
};
use crate::{actor::begin_write, db::now};

/// Changes made by the same actor within this time are undone in one step.
const BURST: i64 = 10 * 60;
const KEEP: i64 = 30;
const KEEP_ALL_FOR: i64 = 7 * 24 * 60 * 60;
const MAX: i64 = 100;

/// Newest first.
pub async fn list(db: &SqlitePool, actor: &Actor, note_id: &str) -> Result<Vec<RevisionInfo>> {
    // One transaction, so the note cannot become private between the two queries.
    let mut tx = db.begin().await?;
    let note = access::find_active(&mut *tx, actor, note_id).await?;
    let from = first_visible(actor, &note)?;
    Ok(revisions::list(&mut *tx, note_id, from).await?)
}

pub async fn read(
    db: &SqlitePool,
    actor: &Actor,
    note_id: &str,
    version: i64,
) -> Result<RevisionText> {
    let mut tx = db.begin().await?;
    let note = access::find_active(&mut *tx, actor, note_id).await?;
    find(&mut tx, actor, &note, version).await
}

/// Writes the text of a revision as a new version, so it can be undone too.
pub async fn restore(
    db: &SqlitePool,
    actor: &Actor,
    note_id: &str,
    version: i64,
    expected_version: i64,
) -> Result<Note> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let note = access::find_active(&mut *tx, &actor, note_id).await?;
    let old = find(&mut tx, &actor, &note, version).await?;
    check_version(&note, expected_version)?;
    let changed = note.info.title != old.title || note.content_md != old.content_md;
    if changed {
        // Also in a burst: the text it wrote is not saved anywhere else.
        save(&mut tx, &actor, &note).await?;
        notes::set_text(&mut *tx, note_id, &old.title, &old.content_md).await?;
    }
    finish(tx, &actor, note, changed).await
}

/// Saves the current text of `note` before `actor` replaces it, once per burst of changes.
pub(super) async fn record(tx: &mut SqliteConnection, actor: &Actor, note: &Note) -> Result<()> {
    let latest = revisions::latest(&mut *tx, &note.info.id).await?;
    // The note may have been last changed by the actor without him having written its text.
    let in_burst = note.info.last_actor == *actor
        && latest.is_some_and(|latest| {
            latest.replaced_by == *actor && latest.created_at > now() - BURST
        });
    if in_burst {
        return Ok(());
    }
    save(tx, actor, note).await
}

async fn save(tx: &mut SqliteConnection, actor: &Actor, note: &Note) -> Result<()> {
    revisions::insert(&mut *tx, note, actor).await?;
    revisions::prune(tx, &note.info.id, KEEP, now() - KEEP_ALL_FOR, MAX).await?;
    Ok(())
}

/// A revision that the actor may not see does not exist for him.
async fn find(
    tx: &mut SqliteConnection,
    actor: &Actor,
    note: &Note,
    version: i64,
) -> Result<RevisionText> {
    if version < first_visible(actor, note)? {
        return Err(Error::NotFound);
    }
    let text = revisions::text(tx, &note.info.id, version).await?;
    text.ok_or(Error::NotFound)
}

/// What the note said before it was shared may be private.
fn first_visible(actor: &Actor, note: &Note) -> Result<i64> {
    match note.shared_from_version {
        _ if access::owns(actor, &note.info) => Ok(0),
        Some(version) => Ok(version),
        None => Err(Error::NotFound),
    }
}

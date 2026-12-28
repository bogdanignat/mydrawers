//! Saving, finding, changing and deleting memories. Every change raises the memory's version.

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Error, Result,
    access::{self, Operation},
    model::{Actor, Memory, MemoryPage, MemoryUpdate, Visibility},
    repository,
};
use crate::actor::{begin_write, fold, line};

const DEFAULT_PAGE: u32 = 50;
const MAX_PAGE: u32 = 100;
const MAX_OWNED: i64 = 500;
const MAX_QUERY_CHARS: usize = 200;
const MAX_QUERY_WORDS: usize = 20;

pub async fn save(
    db: &SqlitePool,
    actor: &Actor,
    topic: Option<&str>,
    text: &str,
    visibility: Visibility,
) -> Result<Memory> {
    let topic = valid_topic(topic.unwrap_or_default())?;
    let text = valid_text(text)?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let id = repository::insert(&mut *tx, &actor, &topic, &text, visibility).await?;
    check_limit(&mut tx, &actor.user.id).await?;
    let saved = access::find(&mut *tx, &actor, &id).await?;
    tx.commit().await?;
    Ok(saved)
}

/// Memories with all the words of `query`, in any order, and with this `visibility`, if given. The
/// last changed first, at most `MAX_PAGE`.
pub async fn list(
    db: &SqlitePool,
    actor: &Actor,
    query: &str,
    visibility: Option<Visibility>,
    limit: Option<u32>,
) -> Result<MemoryPage> {
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err(Error::Invalid(
            "The search can have at most 200 characters.",
        ));
    }
    let words: Vec<_> = query
        .split_whitespace()
        .take(MAX_QUERY_WORDS + 1)
        .map(fold)
        .collect();
    if words.len() > MAX_QUERY_WORDS {
        return Err(Error::Invalid("The search can have at most 20 words."));
    }
    let limit = limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    // One more than asked for, to know if there are others.
    let found = repository::matching(db, &actor.user.id, &words, visibility, limit + 1);
    let mut memories = found.await?;
    let has_more = memories.len() > limit as usize;
    memories.truncate(limit as usize);
    Ok(MemoryPage { memories, has_more })
}

/// Refused if the memory is no longer at `expected_version`. Returns only the new version, because
/// an admin can no longer see the memory of someone else that he made private.
pub async fn update(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    expected_version: i64,
    update: MemoryUpdate,
) -> Result<i64> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let old = access::find(&mut *tx, &actor, id).await?;
    let mut new = old.clone();
    if let Some(visibility) = update.visibility.filter(|new| *new != old.visibility) {
        let operation = match visibility {
            Visibility::Private => Operation::Unshare,
            Visibility::Shared => Operation::Share,
        };
        access::check(&actor, &old, operation)?;
        new.visibility = visibility;
    }
    if let Some(topic) = update.topic {
        new.topic = valid_topic(&topic)?;
    }
    if let Some(text) = update.text {
        new.text = valid_text(&text)?;
    }
    access::check_version(&old, expected_version)?;
    if new.visibility == old.visibility && new.topic == old.topic && new.text == old.text {
        return Ok(old.version);
    }
    let version = repository::update(&mut *tx, &actor, &new).await?;
    tx.commit().await?;
    Ok(version)
}

/// For good: there is no trash and no history.
pub async fn delete(db: &SqlitePool, actor: &Actor, id: &str) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let memory = access::find(&mut *tx, &actor, id).await?;
    access::check(&actor, &memory, Operation::Delete)?;
    repository::delete(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(())
}

fn valid_text(raw: &str) -> Result<String> {
    line(raw, 300).ok_or(Error::Invalid(
        "The text must have between 1 and 300 characters, on one line.",
    ))
}

fn valid_topic(raw: &str) -> Result<String> {
    if raw.trim().is_empty() {
        return Ok(String::new());
    }
    line(raw, 40).ok_or(Error::Invalid(
        "The topic can have at most 40 characters, on one line.",
    ))
}

/// Call it after the change that adds a memory.
async fn check_limit(tx: &mut SqliteConnection, owner_id: &str) -> Result<()> {
    match repository::count(tx, owner_id).await? {
        ..=MAX_OWNED => Ok(()),
        _ => Err(Error::Invalid(
            "A user can have at most 500 memories. Update one, or delete one that is no longer needed.",
        )),
    }
}

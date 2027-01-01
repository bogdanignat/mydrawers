//! Saving, finding, changing and deleting memories. Every change adds a version; no version is ever
//! changed.

use sqlx::SqlitePool;

use super::{
    Error, Result,
    access::{self, Operation},
    input,
    model::{
        Actor, Content, Memory, MemoryPage, MemoryUpdate, Saved,
        Visibility::{self, Private, Shared},
    },
    repository,
};
use crate::actor::{begin_write, fold};

const DEFAULT_PAGE: u32 = 50;
const MAX_PAGE: u32 = 100;
const MAX_OWNED: i64 = 500;
const MAX_VERSIONS: u32 = 100;
const MAX_QUERY_CHARS: usize = 200;
const MAX_QUERY_WORDS: usize = 20;

/// All or none, in the order of `new`. A fact that is already there is not added again.
pub async fn save(db: &SqlitePool, actor: &Actor, new: Vec<Content>) -> Result<Vec<Saved>> {
    let new = input::batch(new)?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let free = MAX_OWNED - repository::count(&mut *tx, &actor.user.id).await?;
    let mut added = 0;
    let mut saved = Vec::with_capacity(new.len());
    for content in &new {
        // Only what the actor can see: "already there" must not reveal the private memories of others.
        // What was added for this batch is found too.
        let similar = repository::with_key_of(&mut *tx, &actor.user.id, content).await?;
        let existing = similar
            .into_iter()
            .find(|memory| is_same_fact(memory, content));
        let already_existed = existing.is_some();
        let memory = match existing {
            Some(memory) => memory,
            None => {
                added += 1;
                let id = repository::insert(&mut tx, &actor, content).await?;
                access::find(&mut *tx, &actor, &id).await?
            }
        };
        saved.push(Saved {
            memory,
            already_existed,
        });
    }
    if added > free {
        return Err(Error::Full { free: free.max(0) });
    }
    tx.commit().await?;
    Ok(saved)
}

/// For two with the same visibility and search key, which does not tell where the topic ends.
fn is_same_fact(memory: &Memory, content: &Content) -> bool {
    fold(&memory.topic) == fold(&content.topic) && fold(&memory.text) == fold(&content.text)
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
    Ok(page(found.await?, limit))
}

/// The versions of a memory, the newest first; all of them without a `limit`.
pub async fn history(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    limit: Option<u32>,
) -> Result<MemoryPage> {
    // At the limit, a shared memory can still get one more version, when it is made private.
    let limit = limit.map_or(MAX_VERSIONS + 1, |limit| limit.clamp(1, MAX_PAGE));
    // One transaction, so that what is checked is also what is read.
    let mut tx = db.begin().await?;
    let memory = access::find(&mut *tx, actor, id).await?;
    access::check(actor, &memory, Operation::ReadHistory)?;
    let versions = repository::versions(&mut *tx, &actor.user.id, id, limit + 1).await?;
    Ok(page(versions, limit))
}

/// `found` has one more than `limit` if there are others.
pub(super) fn page(mut found: Vec<Memory>, limit: u32) -> MemoryPage {
    let has_more = found.len() > limit as usize;
    found.truncate(limit as usize);
    MemoryPage {
        memories: found,
        has_more,
    }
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
    let memory = access::find(&mut *tx, &actor, id).await?;
    let old = memory.content();
    let mut new = old.clone();
    if let Some(visibility) = update.visibility {
        new.visibility = visibility;
    }
    let unshares = (old.visibility, new.visibility) == (Shared, Private);
    if unshares {
        access::check(&actor, &memory, Operation::Unshare)?;
    }
    if let Some(topic) = update.topic {
        new.topic = input::topic(&topic)?;
    }
    if let Some(text) = update.text {
        new.text = input::text(&text)?;
    }
    access::check_version(&memory, expected_version)?;
    if new == old {
        return Ok(memory.version);
    }
    // Its private versions would then belong to a memory that only an admin can delete.
    if (old.visibility, new.visibility) == (Private, Shared) {
        return Err(Error::Invalid(
            "A private memory cannot become shared. Save the fact as a new shared memory with \
             memory_save; this one stays private.",
        ));
    }
    let rewrites = (&new.topic, &new.text) != (&old.topic, &old.text);
    if unshares && rewrites {
        return Err(Error::Invalid(
            "A memory cannot be made private and get another text or topic in the same call. Nothing \
             was changed.",
        ));
    }
    if rewrites && repository::count_versions(&mut *tx, id).await? >= i64::from(MAX_VERSIONS) {
        return Err(Error::Invalid(
            "This memory has reached the limit of 100 versions, so its text and topic can no longer \
             change. Nothing was changed: save the new fact as a new memory with memory_save.",
        ));
    }
    let version = memory.version + 1;
    repository::insert_version(&mut *tx, &actor, id, version, &new).await?;
    tx.commit().await?;
    Ok(version)
}

/// For good, with all its versions: there is no trash. Refused if the memory is no longer at
/// `expected_version`.
pub async fn delete(db: &SqlitePool, actor: &Actor, id: &str, expected_version: i64) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let memory = access::find(&mut *tx, &actor, id).await?;
    access::check(&actor, &memory, Operation::Delete)?;
    access::check_version(&memory, expected_version)?;
    repository::delete(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(())
}

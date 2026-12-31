//! Finding items in all the drawers that the actor sees.

use sqlx::SqlitePool;

use super::{
    Result,
    items::{MAX_PAGE, words},
    model::Actor,
    repository::search,
};
use crate::{actor::fold_search, db::begin_write};

#[derive(Debug, sqlx::FromRow)]
pub struct DrawerSearchHit {
    pub id: String,
    pub drawer_id: String,
    pub drawer_name: String,
    pub title: String,
    pub updated_at: i64,
}

/// Items with all the words of `query`, the last changed first, at most `MAX_PAGE`. None if there are no
/// words.
pub async fn search(
    db: &SqlitePool,
    actor: &Actor,
    query: &str,
    limit: u32,
) -> Result<Vec<DrawerSearchHit>> {
    let words = words(query)?;
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let limit = limit.clamp(1, MAX_PAGE);
    Ok(search::matching(db, &actor.user.id, &words, limit).await?)
}

/// Brings the search keys from before `fold_search` to its form. Safe to repeat: it writes only those that
/// differ.
pub async fn normalize_existing(db: &SqlitePool) -> sqlx::Result<()> {
    let mut outdated = search::non_ascii_keys(db).await?;
    outdated.retain(|(_, key)| fold_search(key) != *key);
    if outdated.is_empty() {
        return Ok(());
    }
    let mut tx = begin_write(db).await?;
    for (id, old) in &outdated {
        // The old key is the folded text of the item, so the new one can be made from it.
        search::replace_key(&mut *tx, id, old, &fold_search(old)).await?;
    }
    tx.commit().await
}

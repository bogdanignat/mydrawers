//! Finding items in all the drawers that the actor sees.

use sqlx::SqlitePool;

use super::{
    Result, invalid,
    items::{MAX_PAGE, words},
    model::{Actor, Item, ItemQuery, ViewSpec},
    repository::search,
    view_spec::DUE_ON,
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

/// An item with what is needed of its drawer.
#[derive(Debug, sqlx::FromRow)]
pub struct FoundItem {
    pub drawer_name: String,
    #[sqlx(try_from = "String")]
    pub view_spec: ViewSpec,
    #[sqlx(flatten)]
    pub item: Item,
}

#[derive(Debug)]
pub struct GlobalItemPage {
    pub items: Vec<FoundItem>,
    pub has_more: bool,
    /// On all pages.
    pub total_matches: i64,
}

/// The last changed first, also without words. Refuses what depends on the fields or the folders of a
/// drawer: each has its own.
pub async fn items(db: &SqlitePool, actor: &Actor, query: &ItemQuery) -> Result<GlobalItemPage> {
    if !query.field_filters.is_empty()
        || query.date_field.as_ref().is_some_and(|key| key != DUE_ON)
        || query.sum_field.is_some()
        || query.group_by.is_some()
    {
        return Err(invalid(
            "`field_filters`, `sum_field`, `group_by` and a `date_field` other than `due_on` need a \
             `drawer_id`: each drawer has its own fields.",
        ));
    }
    if query.filter.folder.is_some() {
        return Err(invalid(
            "Filtering by folder needs a `drawer_id`: each drawer has its own folders.",
        ));
    }
    let words = words(&query.filter.query)?;
    query.days()?;
    let limit = query.page_size()?;
    // One transaction, so the count is of the same items.
    let mut tx = db.begin().await?;
    let user_id = &actor.user.id;
    let total_matches = search::count(&mut *tx, user_id, &words, query).await?;
    let items = search::page(&mut *tx, user_id, &words, query, limit).await?;
    Ok(GlobalItemPage {
        has_more: i64::from(query.filter.offset) + (items.len() as i64) < total_matches,
        items,
        total_matches,
    })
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

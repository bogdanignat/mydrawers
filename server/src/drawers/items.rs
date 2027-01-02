//! Adding, finding and changing the items of a drawer. Every change raises the item's version.

use std::collections::HashMap;

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Result, access, at, folders, invalid,
    model::{Actor, Content, FolderFilter, Item, ItemFilter, ItemPage, ItemUpdate, ViewSpec},
    reminders::MAX_DAYS_BEFORE,
    repository::{
        folders as folder_rows,
        items::{self, InFolders, Wanted},
    },
    revisions,
    view_spec::is_date,
};
use crate::{
    actor::{begin_write, fold_search, line},
    db::now,
};

const MAX_ITEMS_PER_DRAWER: i64 = 1000;
const MAX_BATCH_CREATE: usize = 50;
const MAX_NOTES_CHARS: usize = 10_000;
pub(super) const DEFAULT_PAGE: u32 = 30;
pub(super) const MAX_PAGE: u32 = 100;
const MAX_QUERY_CHARS: usize = 200;
const MAX_QUERY_WORDS: usize = 20;

/// Without a folder. All or none.
pub async fn create(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    new: Vec<ItemUpdate>,
) -> Result<Vec<Item>> {
    let new = new.into_iter().map(|new| (new, None)).collect();
    create_with_folders(db, actor, drawer_id, new).await
}

/// Each in the folder with this id, or at the top level. All or none.
pub async fn create_with_folders(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    new: Vec<(ItemUpdate, Option<String>)>,
) -> Result<Vec<Item>> {
    if !(1..=MAX_BATCH_CREATE).contains(&new.len()) {
        return Err(invalid("Send between 1 and 50 items at once."));
    }
    let (mut tx, actor) = begin_write(db, actor).await?;
    let drawer = access::find_drawer(&mut *tx, &actor, drawer_id).await?;
    let mut created = Vec::with_capacity(new.len());
    for (index, (new, folder_id)) in new.iter().enumerate() {
        let folder_id = folder_id.as_deref();
        let content = async {
            if let Some(folder_id) = folder_id {
                folders::find_in(&mut *tx, drawer_id, folder_id).await?;
            }
            apply(&drawer.view_spec, &Content::default(), new)
        };
        let content = content.await.map_err(|error| at("items", index, error))?;
        let since = remind_since(None, &content);
        let id = items::insert(&mut *tx, &actor, drawer_id, folder_id, &content, since).await?;
        created.push(access::find_item(&mut *tx, &actor, &id).await?);
    }
    check_limit(&mut tx, drawer_id).await?;
    tx.commit().await?;
    Ok(created)
}

pub async fn read(db: &SqlitePool, actor: &Actor, id: &str) -> Result<Item> {
    access::find_item(db, actor, id).await
}

/// In the order that the drawer has chosen, at most `MAX_PAGE`, after the first `filter.offset`.
pub async fn list(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    filter: &ItemFilter,
) -> Result<ItemPage> {
    let words = words(&filter.query)?;
    let limit = filter.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    // One transaction, so the drawer cannot become private between the queries.
    let mut tx = db.begin().await?;
    let drawer = access::find_drawer(&mut *tx, actor, drawer_id).await?;
    let wanted = Wanted {
        words: &words,
        missing_file_text: filter.missing_file_text,
        folders: in_folders(&mut tx, drawer_id, filter.folder.as_ref()).await?,
        newest_by: drawer.view_spec.newest_by.as_deref(),
        // One more than asked for, to know if there are others.
        limit: limit + 1,
        offset: i64::from(filter.offset).min(MAX_ITEMS_PER_DRAWER),
    };
    let mut items = items::matching(&mut *tx, drawer_id, wanted).await?;
    let has_more = items.len() > limit as usize;
    items.truncate(limit as usize);
    Ok(ItemPage { items, has_more })
}

/// The folders that `filter` means in this drawer, which must come from `access::find_drawer`.
pub(super) async fn in_folders(
    tx: &mut SqliteConnection,
    drawer_id: &str,
    filter: Option<&FolderFilter>,
) -> Result<InFolders> {
    Ok(match filter {
        None => InFolders::All,
        Some(FolderFilter::Root) => InFolders::Root,
        Some(FolderFilter::Direct(id)) => {
            InFolders::In(vec![folders::find_in(tx, drawer_id, id).await?.id])
        }
        Some(FolderFilter::Subtree(id)) => {
            folders::find_in(&mut *tx, drawer_id, id).await?;
            let all = folder_rows::list(tx, drawer_id).await?;
            InFolders::In(folders::descendant_ids(&all, id))
        }
    })
}

/// How many items each drawer that the actor sees has, by its id, without the empty ones.
pub async fn counts(db: &SqlitePool, actor: &Actor) -> Result<HashMap<String, i64>> {
    let counts = items::counts(db, &actor.user.id).await?;
    Ok(counts.into_iter().collect())
}

/// Refused if the item is no longer at `expected_version`.
pub async fn update(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    expected_version: i64,
    update: ItemUpdate,
) -> Result<Item> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let item = access::find_item(&mut *tx, &actor, id).await?;
    access::check_version("item", item.version, expected_version)?;
    let drawer = access::find_drawer(&mut *tx, &actor, &item.drawer_id).await?;
    let content = apply(&drawer.view_spec, &item.content, &update)?;
    let updated = replace(&mut tx, &actor, item, &content).await?;
    tx.commit().await?;
    Ok(updated)
}

/// Writes `content` as the next version of `item` and keeps the old one. If they are the same, nothing
/// changes.
pub(super) async fn replace(
    tx: &mut SqliteConnection,
    actor: &Actor,
    item: Item,
    content: &Content,
) -> Result<Item> {
    if *content == item.content {
        return Ok(item);
    }
    let since = remind_since(Some(&item), content);
    revisions::save(tx, actor, &item).await?;
    items::update(&mut *tx, actor, &item.id, content, since).await?;
    access::find_item(tx, actor, &item.id).await
}

const BAD_DATE: &str = "A date must be a real day, as YYYY-MM-DD.";

/// `old` with the changes, validated.
pub(super) fn apply(view_spec: &ViewSpec, old: &Content, update: &ItemUpdate) -> Result<Content> {
    // Also when it is missing: a new item cannot be without one.
    let title = update.title.as_ref().unwrap_or(&old.title);
    let title = line(title, 200)
        .ok_or_else(|| invalid("The title must have between 1 and 200 characters, on one line."))?;
    let notes = update.notes.as_ref().unwrap_or(&old.notes);
    if notes.chars().count() > MAX_NOTES_CHARS {
        return Err(invalid("The notes can have at most 10000 characters."));
    }
    let due_on = match &update.due_on {
        None => old.due_on.clone(),
        Some(day) if day.is_empty() => None,
        Some(day) if is_date(day) => Some(day.clone()),
        Some(_) => return Err(invalid(BAD_DATE)),
    };
    let remind_days_before = match update.remind_days_before {
        // It goes with the date.
        None => old.remind_days_before.filter(|_| due_on.is_some()),
        Some(None) => None,
        Some(Some(days)) if !(0..=MAX_DAYS_BEFORE).contains(&days) => {
            return Err(invalid(
                "A reminder can come between 0 and 365 days before the date.",
            ));
        }
        Some(Some(_)) if due_on.is_none() => {
            return Err(invalid("A reminder needs a due_on date."));
        }
        Some(days) => days,
    };
    Ok(Content {
        title,
        notes: notes.clone(),
        fields: view_spec.apply(&old.fields, &update.fields)?,
        due_on,
        remind_days_before,
    })
}

/// From when the reminder of `new` counts: since it or its date was last changed.
fn remind_since(old: Option<&Item>, new: &Content) -> Option<i64> {
    new.remind_days_before?;
    let same = old.filter(|old| {
        old.content.due_on == new.due_on && old.content.remind_days_before == new.remind_days_before
    });
    same.map_or_else(|| Some(now()), |old| old.remind_since)
}

/// As they are in the search keys.
pub(super) fn words(query: &str) -> Result<Vec<String>> {
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err(invalid("The search can have at most 200 characters."));
    }
    let words = query.split_whitespace().map(fold_search);
    // A word of only combining marks folds to nothing, which every item would contain.
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    match words.len() {
        ..=MAX_QUERY_WORDS => Ok(words),
        _ => Err(invalid("The search can have at most 20 words.")),
    }
}

/// Call it after the change that adds items.
async fn check_limit(tx: &mut SqliteConnection, drawer_id: &str) -> Result<()> {
    match items::count(tx, drawer_id).await? {
        ..=MAX_ITEMS_PER_DRAWER => Ok(()),
        _ => Err(invalid(
            "A drawer can have at most 1000 items, with those in the trash. Only the owner of the \
             drawer can delete those forever, in the web app.",
        )),
    }
}

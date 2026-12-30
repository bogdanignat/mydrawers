//! Numbers that the items of a drawer have over time, in series such as the odometer of a car. Whoever
//! sees the drawer may read, save and delete them, and deleting is final: only drawers and items have a
//! trash. The values of an item in the trash cannot be read, but they count for the limits and keep the
//! unit of their series. So whoever saves a value with the key of a series that only the trash has learns
//! that it exists, with its name and unit, but never its values. This is accepted.

pub mod cursor;
mod input;
pub mod latest;
pub mod model;

use std::collections::HashMap;

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Error, Result, access, at, invalid,
    model::Actor,
    repository::{items, series as series_rows, values as value_rows},
};
use crate::actor::begin_write;
use cursor::ValueCursor;
use input::{BAD_MOMENT, check_batch, is_moment};
use model::{KnownSeries, NewSeries, NewValue, SavedValues, Series, ValueFilter, ValuePage};

const MAX_SERIES_PER_DRAWER: usize = 500;
const MAX_VALUES_PER_DRAWER: i64 = 20_000;
const MAX_KEYS: usize = 20;
const DEFAULT_PAGE: u32 = 200;
const MAX_PAGE: u32 = 1000;

/// The oldest first.
pub async fn series(db: &SqlitePool, actor: &Actor, drawer_id: &str) -> Result<Vec<Series>> {
    // One transaction, so the drawer cannot become private between the two queries.
    let mut tx = db.begin().await?;
    access::find_drawer(&mut *tx, actor, drawer_id).await?;
    Ok(series_rows::visible(&mut *tx, drawer_id).await?)
}

/// Whether the drawer has any series to show.
pub async fn has_any(db: &SqlitePool, actor: &Actor, drawer_id: &str) -> Result<bool> {
    let mut tx = db.begin().await?;
    access::find_drawer(&mut *tx, actor, drawer_id).await?;
    Ok(value_rows::has_any(&mut *tx, drawer_id).await?)
}

/// All or none, as the next version of the item. A value of the same series, item and time is replaced.
/// Of `new_series` it uses only what is missing, and never says which ones already exist.
pub async fn save(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    expected_version: i64,
    new_series: Vec<NewSeries>,
    new: Vec<NewValue>,
) -> Result<SavedValues> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    check_item(&mut tx, &actor, drawer_id, item_id, expected_version).await?;
    let labels = input::labels(new_series)?;
    let new = input::values(new)?;
    series_rows::delete_empty(&mut *tx, drawer_id).await?;
    let known = series_rows::all(&mut *tx, drawer_id).await?.into_iter();
    let mut known: HashMap<_, _> = known.map(|one| (one.key.clone(), one)).collect();
    let mut added = 0;
    for (index, value) in new.iter().enumerate() {
        let key = &value.key;
        if !known.contains_key(key) {
            let label = labels.get(key);
            let label = label.ok_or_else(|| at("values", index, invalid(UNKNOWN_KEY)))?;
            let id = series_rows::insert(&mut *tx, drawer_id, key, label, &value.unit).await?;
            let created = KnownSeries {
                id,
                key: key.clone(),
                unit: value.unit.clone(),
            };
            known.insert(key.clone(), created);
        }
        let KnownSeries { id, unit, .. } = &known[key];
        if *unit != value.unit {
            let message = format!("The unit of `{key}` is `{unit}`. Nothing is converted.");
            return Err(at("values", index, invalid(message)));
        }
        let is_new = value_rows::upsert(&mut *tx, drawer_id, id, item_id, value).await?;
        added += usize::from(is_new);
    }
    check_limits(&mut tx, drawer_id, known.len()).await?;
    let version = items::raise_version(&mut *tx, &actor, item_id).await?;
    tx.commit().await?;
    Ok(SavedValues {
        version,
        added,
        replaced: new.len() - added,
    })
}

/// For good: all these values of the item, or none. Returns the new version of the item.
pub async fn delete(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    expected_version: i64,
    ids: &[String],
) -> Result<i64> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    check_item(&mut tx, &actor, drawer_id, item_id, expected_version).await?;
    check_batch(ids.len())?;
    for (index, id) in ids.iter().enumerate() {
        if !value_rows::delete(&mut *tx, item_id, id).await? {
            return Err(at("ids", index, Error::NotFound("value")));
        }
    }
    let version = items::raise_version(&mut *tx, &actor, item_id).await?;
    tx.commit().await?;
    Ok(version)
}

/// The oldest first, at most `MAX_PAGE`. A series that has values only in the trash does not exist.
pub async fn query(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    mut filter: ValueFilter,
) -> Result<ValuePage> {
    let mut tx = db.begin().await?;
    access::find_drawer(&mut *tx, actor, drawer_id).await?;
    if let Some(item_id) = &filter.item_id {
        find_item(&mut tx, actor, drawer_id, item_id).await?;
    }
    if filter.keys.len() > MAX_KEYS || (filter.keys.is_empty() && filter.item_id.is_none()) {
        return Err(invalid("Send between 1 and 20 keys, an item_id or both."));
    }
    let keys = &filter.keys;
    if !keys.is_empty() && !series_rows::are_visible(&mut *tx, drawer_id, keys).await? {
        return Err(Error::NotFound("series"));
    }
    if !filter
        .from
        .iter()
        .chain(&filter.to)
        .all(|time| is_moment(time))
    {
        return Err(invalid(BAD_MOMENT));
    }
    // Until its last minute.
    filter.to = filter.to.map(|to| match to.contains('T') {
        true => to,
        false => format!("{to}T23:59"),
    });
    let limit = filter.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    // One more than asked for, to know if there is another page.
    let mut values = value_rows::matching(&mut *tx, drawer_id, &filter, limit + 1).await?;
    let more = values.len() > limit as usize;
    values.truncate(limit as usize);
    let next = values.last().filter(|_| more).map(|last| ValueCursor {
        measured_at: last.measured_at.clone(),
        id: last.id.clone(),
    });
    Ok(ValuePage { values, next })
}

const UNKNOWN_KEY: &str = "There is no series with this key. Use one from drawer_series_list or, for \
    a new series, send its key and label in new_series.";

/// The version is checked last, so that it is told only to those who can see the item.
async fn check_item(
    tx: &mut SqliteConnection,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
    expected_version: i64,
) -> Result<()> {
    access::find_drawer(&mut *tx, actor, drawer_id).await?;
    let version = find_item(tx, actor, drawer_id, id).await?;
    access::check_version("item", version, expected_version)
}

/// Returns the version of an item, only if it is in this drawer.
async fn find_item(
    tx: &mut SqliteConnection,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
) -> Result<i64> {
    let item = access::find_item(tx, actor, id).await?;
    match item.drawer_id == drawer_id {
        true => Ok(item.version),
        false => Err(Error::NotFound("item")),
    }
}

/// Call it after the change that adds values.
async fn check_limits(tx: &mut SqliteConnection, drawer_id: &str, series: usize) -> Result<()> {
    if series > MAX_SERIES_PER_DRAWER {
        return Err(invalid(
            "A drawer can have at most 500 series, with those of the items in the trash.",
        ));
    }
    match value_rows::count(tx, drawer_id).await? {
        ..=MAX_VALUES_PER_DRAWER => Ok(()),
        _ => Err(invalid(
            "A drawer can have at most 20000 values, with those of the items in the trash.",
        )),
    }
}

//! The newest values, for the web pages.

use sqlx::SqlitePool;

use super::{
    MAX_SERIES_PER_DRAWER,
    model::{ItemValues, LatestValues, ShownSeries, ValueFilter},
};
use crate::{
    actor::fold,
    drawers::{
        Error, Result, access,
        model::Actor,
        repository::{series, values},
    },
};

const LATEST: u32 = 500;
/// How many times are shown for an item.
const MOMENTS: usize = 12;

pub async fn of_item(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
) -> Result<ItemValues> {
    let mut tx = db.begin().await?;
    access::find_drawer(&mut *tx, actor, drawer_id).await?;
    let mut newest = values::newest_of_item(&mut *tx, drawer_id, item_id).await?;
    newest.sort_by_cached_key(|one| (fold(&one.value.label), one.value.key.clone()));
    // One more than shown, to know if there are others.
    let limit = MOMENTS as u32 + 1;
    let mut moments = values::moments_of_item(&mut *tx, drawer_id, item_id, limit).await?;
    let has_older = moments.len() > MOMENTS;
    moments.truncate(MOMENTS);
    let since_oldest = ValueFilter {
        item_id: Some(item_id.to_owned()),
        from: moments.last().cloned(),
        ..ValueFilter::default()
    };
    // An item has one value in a series at a time, so this leaves none out.
    let limit = (MOMENTS * MAX_SERIES_PER_DRAWER) as u32;
    let recent = values::matching(&mut *tx, drawer_id, &since_oldest, limit).await?;
    Ok(ItemValues {
        newest,
        moments,
        has_older,
        recent,
    })
}

/// Of the series with this key or, without a key, of the first one. Only those of this item, if given.
pub async fn of_series(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    key: Option<&str>,
    item_id: Option<&str>,
) -> Result<ShownSeries> {
    // One transaction, so that the values have the unit of the series that is shown.
    let mut tx = db.begin().await?;
    access::find_drawer(&mut *tx, actor, drawer_id).await?;
    let item = match item_id {
        Some(id) => Some(access::find_item_in(&mut *tx, actor, drawer_id, id).await?),
        None => None,
    };
    let all = series::visible(&mut *tx, drawer_id).await?;
    let shown = match key {
        Some(key) => {
            let found = all.iter().find(|series| series.key == key);
            Some(found.ok_or(Error::NotFound("series"))?)
        }
        None => all.first(),
    };
    let shown = shown.cloned();
    let mut latest = LatestValues::default();
    if let Some(series) = &shown {
        // One more than shown, to know if there are others.
        let (key, limit) = (&series.key, LATEST + 1);
        latest.values =
            values::latest(&mut *tx, drawer_id, key, item_id, None, None, limit).await?;
        latest.has_more = latest.values.len() > LATEST as usize;
        latest.values.truncate(LATEST as usize);
    }
    Ok(ShownSeries {
        all,
        shown,
        item,
        latest,
    })
}

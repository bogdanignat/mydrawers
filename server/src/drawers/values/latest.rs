//! The newest values, for the web pages.

use sqlx::{SqliteConnection, SqlitePool};

use super::model::{LatestValues, ShownSeries};
use crate::drawers::{
    Error, Result, access,
    model::Actor,
    repository::{series, values},
};

const LATEST: u32 = 500;

/// Of an item, from all its series.
pub async fn of_item(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
) -> Result<LatestValues> {
    let mut tx = db.begin().await?;
    access::find_drawer(&mut *tx, actor, drawer_id).await?;
    latest(&mut tx, drawer_id, None, Some(item_id)).await
}

/// Of the series with this key or, without a key, of the first one.
pub async fn of_series(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    key: Option<&str>,
) -> Result<ShownSeries> {
    // One transaction, so that the values have the unit of the series that is shown.
    let mut tx = db.begin().await?;
    access::find_drawer(&mut *tx, actor, drawer_id).await?;
    let all = series::visible(&mut *tx, drawer_id).await?;
    let shown = match key {
        Some(key) => {
            let found = all.iter().find(|series| series.key == key);
            Some(found.ok_or(Error::NotFound("series"))?)
        }
        None => all.first(),
    };
    let shown = shown.cloned();
    let latest = match &shown {
        Some(series) => latest(&mut tx, drawer_id, Some(&series.key), None).await?,
        None => LatestValues::default(),
    };
    Ok(ShownSeries { all, shown, latest })
}

async fn latest(
    tx: &mut SqliteConnection,
    drawer_id: &str,
    key: Option<&str>,
    item_id: Option<&str>,
) -> Result<LatestValues> {
    // One more than shown, to know if there are others.
    let mut values = values::latest(tx, drawer_id, key, item_id, LATEST + 1).await?;
    let has_more = values.len() > LATEST as usize;
    values.truncate(LATEST as usize);
    Ok(LatestValues { values, has_more })
}

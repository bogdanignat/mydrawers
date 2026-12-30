//! The values of a series, as a chart and a table.

use askama::Template;
use axum::{
    extract::{Query, State, rejection::QueryRejection},
    response::Response,
};
use serde::Deserialize;

use super::{
    Segments, Shell, WebActor, address,
    chart::{self, Chart},
    day, render,
};
use crate::{
    AppState,
    drawers::{
        model::{Drawer, Item},
        service,
        values::{
            self,
            model::{LatestValues, NewestValue, Series, Value},
        },
    },
    error::AppError,
};

#[derive(Template)]
#[template(path = "drawers/values.html")]
struct ValuesPage {
    shell: Shell,
    drawer: Drawer,
    /// The key and the name of each series.
    choices: Vec<(String, String)>,
    /// None if the drawer has no series.
    series: Option<Series>,
    /// Only its values are shown.
    item: Option<Item>,
    latest: LatestValues,
    chart: Option<Chart>,
}

#[derive(Deserialize)]
pub struct ValuesQuery {
    key: Option<String>,
    item: Option<String>,
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    query: Result<Query<ValuesQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(ValuesQuery { key, item }) = query?;
    let drawer = service::read(&state.db, &actor, &id).await?;
    let (key, item) = (key.as_deref(), item.as_deref());
    let found = values::latest::of_series(&state.db, &actor, &id, key, item).await?;
    let choices = found.all.iter().map(|one| (one.key.clone(), name(one)));
    let mut shell = Shell::open(&state, &actor.user, &address(&id)).await?;
    shell.custom_drawer = Some((address(&id), drawer.name.clone()));
    render(&ValuesPage {
        shell,
        drawer,
        choices: choices.collect(),
        series: found.shown,
        item: found.item,
        chart: chart::chart(&found.latest.values),
        latest: found.latest,
    })
}

fn name(series: &Series) -> String {
    format!("{} ({})", series.label, series.unit)
}

pub fn series_address(drawer_id: &str, key: &str) -> String {
    format!("{}/values?key={key}", address(drawer_id))
}

/// From the page of an item: to its values in the series or, if it has only one, to those of all items.
pub fn history_address(drawer_id: &str, newest: &NewestValue) -> String {
    let series = series_address(drawer_id, &newest.value.key);
    match newest.value_count {
        1 => series,
        _ => format!("{series}&item={}", newest.value.item_id),
    }
}

/// Very large and very small numbers would otherwise have hundreds of digits.
pub fn number(number: &f64) -> String {
    match number.abs() {
        0.0 | 1e-6..1e15 => number.to_string(),
        _ => format!("{number:e}"),
    }
}

/// Between which limits the value is considered normal.
pub fn normal(value: &Value) -> Option<String> {
    match (
        value.low.as_ref().map(number),
        value.high.as_ref().map(number),
    ) {
        (Some(low), Some(high)) => Some(format!("{low} to {high}")),
        (Some(low), None) => Some(format!("from {low}")),
        (None, Some(high)) => Some(format!("up to {high}")),
        (None, None) => None,
    }
}

/// When a value was measured, as people read it.
pub fn moment(measured_at: &str) -> String {
    match measured_at.split_once('T') {
        Some((date, time)) => format!("{}, {time}", day(date)),
        None => day(measured_at),
    }
}

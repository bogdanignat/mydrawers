//! The values of a series, as a chart and a table.

use askama::Template;
use axum::{
    extract::{Query, State, rejection::QueryRejection},
    response::Response,
};
use serde::Deserialize;

use super::{
    Segments, Shell, WebActor, address, day,
    figure::{self, Figure},
    render,
};
use crate::{
    AppState,
    drawers::{
        model::{Drawer, Item},
        service,
        values::{
            self,
            model::{NewestValue, Series, Value},
        },
    },
    error::AppError,
};

/// In characters, for what the chart tells about a value.
const LONGEST_LINE: usize = 80;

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
    /// None if there are no values to show.
    figure: Option<Figure>,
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
    let of_all_items = found.item.is_none();
    let choices = found.all.iter();
    let choices = choices.map(|one| (one.key.clone(), name(one, of_all_items)));
    let mut shell = Shell::open(&state, &actor.user, &address(&id)).await?;
    shell.custom_drawer = Some((address(&id), drawer.name.clone()));
    let series = found.shown;
    let figure = series.as_ref();
    let figure = figure.and_then(|series| figure::of_series(series, found.latest));
    render(&ValuesPage {
        shell,
        drawer,
        choices: choices.collect(),
        series,
        item: found.item,
        figure,
    })
}

/// The last value of a series can be from any item, so it tells nothing about a single one.
fn name(series: &Series, of_all_items: bool) -> String {
    let is_outside = of_all_items && series.last_outside().is_some();
    let outside = if is_outside { " · outside limits" } else { "" };
    format!("{} ({}){outside}", series.label, series.unit)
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

/// What the chart tells about a value, a line for each thing.
pub fn about(value: &Value, with_item: &bool) -> String {
    let side = value.outside().map(|side| format!(" {side}"));
    let amount = format!("{} {}", number(&value.value), value.unit);
    let lines = [
        // The unit of a field can be missing.
        Some(amount.trim_end().to_owned() + &side.unwrap_or_default()),
        Some(moment(&value.measured_at)),
        normal(value).map(|normal| format!("Normal: {normal}")),
        with_item.then(|| value.item_title.clone()),
        value.note.clone(),
    ];
    let lines: Vec<_> = lines.iter().flatten().map(|line| shortened(line)).collect();
    lines.join("\n")
}

fn shortened(text: &str) -> String {
    match text.char_indices().nth(LONGEST_LINE) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// When a value was measured, as people read it.
pub fn moment(measured_at: &str) -> String {
    match measured_at.split_once('T') {
        Some((date, time)) => format!("{}, {time}", day(date)),
        None => day(measured_at),
    }
}

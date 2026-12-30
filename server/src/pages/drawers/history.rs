//! The values of an item over time: a row for each series and a column for each time.

use std::collections::HashMap;

use crate::drawers::values::model::{ItemValues, NewestValue, Value};

pub struct History<'a> {
    /// The newest first.
    pub moments: &'a [String],
    pub rows: Vec<Row<'a>>,
    pub has_older: bool,
    /// Some of the values that are shown have a note.
    pub has_notes: bool,
}

pub struct Row<'a> {
    pub newest: &'a NewestValue,
    /// One for each time, also where the series has no value.
    pub cells: Vec<Option<&'a Value>>,
}

/// None if there is only one time.
pub fn history(values: &ItemValues) -> Option<History<'_>> {
    if values.moments.len() < 2 {
        return None;
    }
    let recent = values.recent.iter();
    let by_place: HashMap<_, _> = recent
        .map(|value| ((&value.key, &value.measured_at), value))
        .collect();
    let rows = values.newest.iter().map(|newest| {
        let key = &newest.value.key;
        let cells = values.moments.iter();
        let cells = cells.map(|moment| by_place.get(&(key, moment)).copied());
        Row {
            newest,
            cells: cells.collect(),
        }
    });
    Some(History {
        moments: &values.moments,
        rows: rows.collect(),
        has_older: values.has_older,
        has_notes: values.recent.iter().any(|value| value.note.is_some()),
    })
}

//! What a new value and a new series must look like, whatever the drawer already has.

use std::collections::{HashMap, HashSet};

use chrono::NaiveTime;

use super::model::{NewSeries, NewValue};
use crate::{
    actor::line,
    drawers::{
        Result, at, invalid,
        view_spec::{is_date, is_key},
    },
};

const MAX_BATCH: usize = 200;

/// Of values, of ids or of new series.
pub fn check_batch(size: usize) -> Result<()> {
    match size {
        1..=MAX_BATCH => Ok(()),
        _ => Err(invalid("Send between 1 and 200 at once.")),
    }
}

/// The label of each new series, by its key.
pub fn labels(new: Vec<NewSeries>) -> Result<HashMap<String, String>> {
    if !new.is_empty() {
        check_batch(new.len())?;
    }
    let mut labels = HashMap::new();
    for (index, NewSeries { key, label }) in new.into_iter().enumerate() {
        let refused = |message| at("new_series", index, invalid(message));
        if !is_key(&key) {
            return Err(refused(
                "The key of a series must have between 1 and 30 characters: a-z, 0-9 and _.",
            ));
        }
        let label = line(&label, 40).ok_or_else(|| {
            refused("The label of a series must have between 1 and 40 characters, on one line.")
        })?;
        if labels.insert(key, label).is_some() {
            return Err(refused("Two series cannot have the same key."));
        }
    }
    Ok(labels)
}

/// With their texts trimmed, if all are valid and different.
pub fn values(new: Vec<NewValue>) -> Result<Vec<NewValue>> {
    check_batch(new.len())?;
    let mut places = HashSet::new();
    let mut valid = Vec::with_capacity(new.len());
    for (index, new) in new.into_iter().enumerate() {
        let new = value(new).map_err(|error| at("values", index, error))?;
        if !places.insert((new.key.clone(), new.measured_at.clone())) {
            let twice = "Another value in this call has the same key and measured_at.";
            return Err(at("values", index, invalid(twice)));
        }
        valid.push(new);
    }
    Ok(valid)
}

fn value(new: NewValue) -> Result<NewValue> {
    let unit = line(&new.unit, 20)
        .ok_or_else(|| invalid("The unit must have between 1 and 20 characters, on one line."))?;
    if !is_moment(&new.measured_at) {
        return Err(invalid(BAD_MOMENT));
    }
    let mut numbers = [Some(new.value), new.low, new.high].into_iter().flatten();
    if !numbers.all(f64::is_finite) {
        return Err(invalid("The value, low and high must be finite numbers."));
    }
    if new.low.zip(new.high).is_some_and(|(low, high)| low > high) {
        return Err(invalid("`low` cannot be greater than `high`."));
    }
    let note = new.note.filter(|note| !note.trim().is_empty());
    let note = note.map(|note| {
        line(&note, 200)
            .ok_or_else(|| invalid("The note can have at most 200 characters, on one line."))
    });
    Ok(NewValue {
        unit,
        note: note.transpose()?,
        ..new
    })
}

pub const BAD_MOMENT: &str = "A time must be a real day, as YYYY-MM-DD, or a day with the hour and \
    the minute, as YYYY-MM-DDTHH:MM, without seconds and without a time zone.";

/// `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`, exactly.
pub fn is_moment(raw: &str) -> bool {
    let Some((day, time)) = raw.split_once('T') else {
        return is_date(raw);
    };
    let parsed = NaiveTime::parse_from_str(time, "%H:%M");
    // chrono also reads `8:5`.
    is_date(day) && parsed.is_ok_and(|parsed| parsed.format("%H:%M").to_string() == time)
}

//! Validation and normalization of what actors write.

use super::{Error, Result};
use crate::actor::line;

pub const MAX_BATCH: usize = 50;
const MAX_DETAILS_BYTES: usize = 4 * 1024;

pub fn list_name(raw: &str) -> Result<String> {
    line(raw, 100).ok_or(Error::Invalid(
        "The list name must have between 1 and 100 characters, on one line.",
    ))
}

pub fn title(raw: &str) -> Result<String> {
    line(raw, 200).ok_or(Error::Invalid(
        "The title must have between 1 and 200 characters, on one line.",
    ))
}

pub fn details(raw: &str) -> Result<String> {
    if raw.len() > MAX_DETAILS_BYTES {
        return Err(Error::Invalid("The details can have at most 4 KB."));
    }
    Ok(raw.to_owned())
}

pub fn duration(minutes: i64) -> Result<i64> {
    match minutes {
        1..=1440 => Ok(minutes),
        _ => Err(Error::Invalid(
            "The duration must be between 1 and 1440 minutes.",
        )),
    }
}

pub fn check_batch(size: usize) -> Result<()> {
    match size {
        1..=MAX_BATCH => Ok(()),
        _ => Err(Error::Invalid("Send between 1 and 50 elements at once.")),
    }
}

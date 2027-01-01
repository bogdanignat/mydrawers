//! Checks what comes from a client.

use super::{Error, Result, model::Content};
use crate::actor::line;

const MAX_BATCH: usize = 20;

pub fn batch(new: Vec<Content>) -> Result<Vec<Content>> {
    if !(1..=MAX_BATCH).contains(&new.len()) {
        return Err(Error::Invalid("Send between 1 and 20 memories at once."));
    }
    let checked = new.into_iter().enumerate().map(|(index, new)| {
        content(new).map_err(|error| Error::At {
            index,
            error: Box::new(error),
        })
    });
    checked.collect()
}

fn content(new: Content) -> Result<Content> {
    Ok(Content {
        visibility: new.visibility,
        topic: topic(&new.topic)?,
        text: text(&new.text)?,
    })
}

pub fn text(raw: &str) -> Result<String> {
    line(raw, 300).ok_or(Error::Invalid(
        "The text must have between 1 and 300 characters, on one line.",
    ))
}

pub fn topic(raw: &str) -> Result<String> {
    if raw.trim().is_empty() {
        return Ok(String::new());
    }
    line(raw, 40).ok_or(Error::Invalid(
        "The topic can have at most 40 characters, on one line.",
    ))
}

//! Where a page of values ends, as text that a client sends back to get the next one.

use std::{fmt, str::FromStr};

use uuid::Uuid;

use super::input::is_moment;
use crate::drawers::{Error, invalid};

/// The last value of the previous page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueCursor {
    pub measured_at: String,
    pub id: String,
}

impl fmt::Display for ValueCursor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}_{}", self.measured_at, self.id)
    }
}

impl FromStr for ValueCursor {
    type Err = Error;

    /// Accepts only what `Display` writes.
    fn from_str(text: &str) -> Result<Self, Error> {
        let parse = || {
            let (measured_at, id) = text.split_once('_')?;
            Some(Self {
                measured_at: is_moment(measured_at).then(|| measured_at.to_owned())?,
                id: Uuid::try_parse(id).ok()?.to_string(),
            })
        };
        // The id can also be parsed in other forms, such as uppercase.
        parse()
            .filter(|cursor| cursor.to_string() == text)
            .ok_or_else(|| invalid("The cursor is not valid."))
    }
}

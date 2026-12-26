//! Where a page of notes ends, as text that a client sends back to get the next one.

use std::{fmt, str::FromStr};

use uuid::Uuid;

use super::Error;

/// The last note of the previous page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub updated_at: i64,
    pub id: String,
}

impl fmt::Display for Cursor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}_{}", self.updated_at, self.id)
    }
}

impl FromStr for Cursor {
    type Err = Error;

    /// Accepts only what `Display` writes.
    fn from_str(text: &str) -> Result<Self, Error> {
        let parse = || {
            let (updated_at, id) = text.split_once('_')?;
            Some(Self {
                updated_at: updated_at.parse().ok()?,
                id: Uuid::try_parse(id).ok()?.to_string(),
            })
        };
        // The parsers above also take other forms, like `+1` or an uppercase id.
        parse()
            .filter(|cursor| cursor.to_string() == text)
            .ok_or(Error::Invalid("The cursor is not valid."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0193f5a0-7c1e-7b52-8a4e-3f2d1c0b9a87";

    #[test]
    fn only_the_written_form_is_read_back() {
        let cursor = Cursor {
            updated_at: 1_700_000_000,
            id: ID.to_owned(),
        };
        let text = format!("1700000000_{ID}");
        assert_eq!(cursor.to_string(), text);
        assert_eq!(text.parse::<Cursor>().unwrap(), cursor);

        for invalid in [
            String::new(),
            "_".to_owned(),
            "1700000000".to_owned(),
            "1700000000_".to_owned(),
            "1700000000_x".to_owned(),
            ID.to_owned(),
            format!("_{ID}"),
            format!("x_{ID}"),
            format!("+1_{ID}"),
            format!("01_{ID}"),
            format!("9223372036854775808_{ID}"),
            format!("1_{}", ID.to_uppercase()),
            format!("1_{}", ID.replace('-', "")),
            format!("1_{{{ID}}}"),
            format!(" {text}"),
            format!("{text}\n"),
            format!("{text}_"),
        ] {
            let parsed = invalid.parse::<Cursor>();
            assert!(matches!(parsed, Err(Error::Invalid(_))), "{invalid:?}");
        }
    }
}

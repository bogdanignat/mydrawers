//! The color of a drawer. The user's own is kept as numbers, so nothing else can get in a page.

use std::fmt;

use serde::{Deserialize, Serialize};

const EXPECTED: &str = "the accent must be slate, amber, emerald, sky, rose or violet, or any color \
    as #rrggbb, such as #c2410c";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Accent {
    #[default]
    Slate,
    Amber,
    Emerald,
    Sky,
    Rose,
    Violet,
    /// Red, green and blue.
    Custom([u8; 3]),
}

const NAMED: [Accent; 6] = [
    Accent::Slate,
    Accent::Amber,
    Accent::Emerald,
    Accent::Sky,
    Accent::Rose,
    Accent::Violet,
];

impl fmt::Display for Accent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Slate => "slate",
            Self::Amber => "amber",
            Self::Emerald => "emerald",
            Self::Sky => "sky",
            Self::Rose => "rose",
            Self::Violet => "violet",
            Self::Custom([red, green, blue]) => {
                return write!(f, "#{red:02x}{green:02x}{blue:02x}");
            }
        })
    }
}

impl From<Accent> for String {
    fn from(accent: Accent) -> Self {
        accent.to_string()
    }
}

impl TryFrom<String> for Accent {
    type Error = &'static str;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        if let Some(named) = NAMED.into_iter().find(|named| named.to_string() == raw) {
            return Ok(named);
        }
        let hex = raw.strip_prefix('#').ok_or(EXPECTED)?;
        // `from_str_radix` also reads a sign.
        if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(EXPECTED);
        }
        let color = u32::from_str_radix(hex, 16).map_err(|_| EXPECTED)?;
        let [_, red, green, blue] = color.to_be_bytes();
        Ok(Self::Custom([red, green, blue]))
    }
}

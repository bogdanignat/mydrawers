//! Unix seconds as people read them. In UTC, because only the browser knows the user's time zone;
//! `app.js` translates them there.

use chrono::DateTime;

pub fn iso(seconds: &i64) -> String {
    format(*seconds, "%Y-%m-%dT%H:%M:%SZ")
}

pub fn readable(seconds: &i64) -> String {
    format(*seconds, "%-d %b %Y, %H:%M UTC")
}

fn format(seconds: i64, format: &str) -> String {
    let time = DateTime::from_timestamp(seconds, 0).unwrap_or_default();
    time.format(format).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_in_utc() {
        assert_eq!(iso(&1_709_164_805), "2024-02-29T00:00:05Z");
        assert_eq!(readable(&1_709_164_805), "29 Feb 2024, 00:00 UTC");
    }
}

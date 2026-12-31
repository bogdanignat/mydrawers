//! Numbers with at most 6 decimals, added up exactly: a sum of money may not go through `f64`.

use std::fmt;

const DECIMALS: usize = 6;
const SCALE: u128 = 1_000_000;
/// So that the sum of many still fits.
const MAX_WHOLE_DIGITS: usize = 15;

/// In millionths.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Decimal(i128);

impl Decimal {
    /// Only plain numbers, such as `-12.5`: not `1e3`, `+1` or `.5`.
    pub fn parse(raw: &str) -> Option<Self> {
        let digits = raw.strip_prefix('-').unwrap_or(raw);
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, "0"));
        let is_plain = |part: &str, max: usize| {
            (1..=max).contains(&part.len()) && part.bytes().all(|one| one.is_ascii_digit())
        };
        if !is_plain(whole, MAX_WHOLE_DIGITS) || !is_plain(fraction, DECIMALS) {
            return None;
        }
        let millionths: i128 = format!("{whole}{fraction:0<DECIMALS$}").parse().ok()?;
        Some(Self(match raw.starts_with('-') {
            true => -millionths,
            false => millionths,
        }))
    }

    /// `None` if the sum is too large.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }
}

/// Without the zeros at the end: `19.5`, not `19.500000`.
impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let (whole, fraction) = (self.0.unsigned_abs() / SCALE, self.0.unsigned_abs() % SCALE);
        let text = format!("{sign}{whole}.{fraction:0DECIMALS$}");
        f.write_str(text.trim_end_matches('0').trim_end_matches('.'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_numbers_are_read_and_written_exactly() {
        for (raw, written) in [
            ("0", "0"),
            ("-0", "0"),
            ("007", "7"),
            ("100", "100"),
            ("20.000000", "20"),
            ("19.500000", "19.5"),
            ("-0.25", "-0.25"),
            ("0.000001", "0.000001"),
            ("-999999999999999.999999", "-999999999999999.999999"),
        ] {
            let read = Decimal::parse(raw).unwrap();
            assert_eq!(read.to_string(), written, "{raw}");
        }
    }

    #[test]
    fn other_numbers_are_refused() {
        for raw in [
            "",
            "-",
            "--1",
            "+1",
            ".5",
            "5.",
            "1.2.3",
            "1e3",
            "1,5",
            " 1",
            "٣",
            "inf",
            "NaN",
            "many",
            "0.0000001",
            "1000000000000000",
        ] {
            assert_eq!(Decimal::parse(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn sums_are_exact() {
        for (one, other, sum) in [
            ("19.99", "0.01", "20"),
            ("0.1", "0.2", "0.3"),
            ("-5.5", "5.25", "-0.25"),
            ("0.000001", "0.000009", "0.00001"),
        ] {
            let (one, other) = (Decimal::parse(one), Decimal::parse(other));
            let added = one.unwrap().checked_add(other.unwrap());
            assert_eq!(added.unwrap().to_string(), sum);
        }
        assert_eq!(Decimal(i128::MAX).checked_add(Decimal(1)), None);
        assert_eq!(Decimal(i128::MIN).checked_add(Decimal(-1)), None);
    }

    #[test]
    fn they_compare_as_numbers() {
        let ordered = ["-10", "-9.5", "0", "9", "10"].map(|raw| Decimal::parse(raw).unwrap());
        assert!(ordered.is_sorted());
    }
}

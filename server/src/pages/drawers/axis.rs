//! The axes of the chart of a series: the scale and the labels. `ui/static/chart-view.js` does the same when a
//! part of the time is enlarged, so a change here is needed in both.

use chrono::{DateTime, NaiveDateTime};

/// At most how many steps the vertical axis has.
const STEPS: u8 = 5;
/// The labels of a shorter time also have the hour.
const LONG: f64 = 3.0 * 24.0 * 60.0;

/// What the vertical axis shows. Differences are between halves, because that of two very large numbers can
/// be infinite.
pub struct Scale {
    low: f64,
    high: f64,
}

impl Scale {
    /// With a margin, so that no point is on the edge.
    pub fn around(lowest: f64, highest: f64) -> Self {
        let half = highest / 2.0 - lowest / 2.0;
        let margin = match half > 1e-300 {
            true => half / 10.0,
            false if lowest.abs() > 1e-300 => lowest.abs() / 10.0,
            false => 1.0,
        };
        Self {
            low: (lowest - margin).max(f64::MIN),
            high: (highest + margin).min(f64::MAX),
        }
    }

    pub fn down(&self, number: f64) -> f64 {
        let half = self.high / 2.0 - self.low / 2.0;
        percent(1.0 - (number / 2.0 - self.low / 2.0) / half)
    }

    /// The round numbers of the axis.
    pub fn amounts(&self) -> Vec<f64> {
        let least = (self.high / 2.0 - self.low / 2.0) / (f64::from(STEPS) / 2.0);
        let power = least.log10().floor();
        // Read from text, because calculated it would be 0.30000000000000004.
        let number = |digits: f64| format!("{digits}e{power}").parse().unwrap_or(f64::NAN);
        let mut digits = [1.0, 2.0, 5.0].into_iter();
        let digit = digits.find(|digit| number(*digit) >= least);
        let digit = digit.unwrap_or(10.0);
        let first = (self.low / number(digit)).ceil();
        let amounts = (0..=STEPS).map(|step| number((first + f64::from(step)) * digit));
        amounts.filter(|amount| *amount <= self.high).collect()
    }
}

/// A number of the vertical axis, which has little room.
pub fn label(amount: f64) -> String {
    let (plain, short) = (amount.to_string(), format!("{amount:e}"));
    match plain.len() > 8 && short.len() < plain.len() {
        true => short,
        false => plain,
    }
}

/// The labels of the horizontal axis: the place of each, as a percentage, its `text-anchor` and its text. At the
/// start, in the middle and at the end, or only one if everything was measured at the same time.
pub fn dates(first: f64, last: f64) -> Vec<(u8, &'static str, String)> {
    let range = last - first;
    let format = match range > 0.0 && range < LONG {
        true => "%-d %b, %H:%M",
        false => "%-d %b %Y",
    };
    let places = [(0, "start"), (50, "middle"), (100, "end")].into_iter();
    let places = places.filter(|(place, _)| range > 0.0 || *place == 50);
    let dates = places.map(|(place, anchor)| {
        let minutes = first + range * f64::from(place) / 100.0;
        let time = DateTime::from_timestamp((minutes * 60.0) as i64, 0).unwrap_or_default();
        (place, anchor, time.format(format).to_string())
    });
    dates.collect()
}

pub fn percent(part: f64) -> f64 {
    (part * 10_000.0).round() / 100.0
}

/// A day without a time counts from its start.
pub fn minutes(measured_at: &str) -> f64 {
    let whole = match measured_at.contains('T') {
        true => measured_at.to_owned(),
        false => format!("{measured_at}T00:00"),
    };
    let moment = NaiveDateTime::parse_from_str(&whole, "%Y-%m-%dT%H:%M");
    moment.map_or(0.0, |moment| (moment.and_utc().timestamp() / 60) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_axis_has_round_numbers_for_any_values() {
        for (lowest, highest, expected) in [
            (100.0, 300.0, &["100", "150", "200", "250", "300"][..]),
            (0.1, 0.3, &["0.1", "0.15", "0.2", "0.25", "0.3"]),
            (-1.0, 1.0, &["-1", "-0.5", "0", "0.5", "1"]),
            (5.0, 5.0, &["4.6", "4.8", "5", "5.2", "5.4"]),
            (0.0, 0.0, &["-1", "-0.5", "0", "0.5", "1"]),
            (0.0, 5e-324, &["-1", "-0.5", "0", "0.5", "1"]),
            (0.0, 4e9, &["0", "1e9", "2e9", "3e9", "4e9"]),
            (-1e308, 1e308, &["-1e308", "-5e307", "0", "5e307", "1e308"]),
        ] {
            let labels: Vec<_> = Scale::around(lowest, highest).amounts();
            let labels: Vec<_> = labels.into_iter().map(label).collect();
            assert_eq!(labels, expected, "{lowest} {highest}");
        }
        for (lowest, highest) in [(f64::MIN, f64::MAX), (1e300, 1e300_f64.next_up())] {
            let scale = Scale::around(lowest, highest);
            let places = [scale.down(lowest), scale.down(highest)];
            assert!(places.iter().all(|place| (0.0..=100.0).contains(place)));
            assert!(scale.amounts().len() <= 6);
        }
    }

    #[test]
    fn the_dates_have_the_hour_only_for_a_short_time() {
        // The start of 1 January 2026.
        let first = 29_453_760.0;
        for (hours, expected) in [
            (96.0, &["1 Jan 2026", "3 Jan 2026", "5 Jan 2026"][..]),
            (36.0, &["1 Jan, 00:00", "1 Jan, 18:00", "2 Jan, 12:00"]),
            (0.0, &["1 Jan 2026"]),
        ] {
            let dates = dates(first, first + hours * 60.0).into_iter();
            let texts: Vec<_> = dates.map(|(_, _, text)| text).collect();
            assert_eq!(texts, expected);
        }
    }
}

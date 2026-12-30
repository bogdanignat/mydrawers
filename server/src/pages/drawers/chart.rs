//! Where the values of a series are on its chart, which the template draws.

use std::collections::BTreeMap;

use chrono::NaiveDateTime;

use crate::drawers::values::model::Value;

pub const WIDTH: f64 = 600.0;
pub const HEIGHT: f64 = 200.0;
/// So that the points on the edges are drawn whole.
const MARGIN: f64 = 6.0;

#[derive(Clone, Copy)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    /// The value is outside its limits.
    pub is_outside: bool,
}

pub struct Chart {
    /// One for each value, in the same order.
    pub points: Vec<Point>,
    /// Each with at least two points.
    pub lines: Vec<Vec<Point>>,
    /// How many values are outside their limits.
    pub outside: usize,
    pub lowest: f64,
    pub highest: f64,
}

/// None without values.
pub fn chart(values: &[Value]) -> Option<Chart> {
    let numbers: Vec<_> = values.iter().map(|value| value.value).collect();
    let times: Vec<_> = values.iter().map(|one| minutes(&one.measured_at)).collect();
    let (lowest, highest) = ends(&numbers)?;
    let across = places(&times)?.into_iter();
    // The top of the chart is 0.
    let down = places(&numbers)?.into_iter().map(|place| 1.0 - place);
    let points = across.zip(down).zip(values).map(|((x, y), value)| Point {
        x: within(WIDTH, x),
        y: within(HEIGHT, y),
        is_outside: value.outside().is_some(),
    });
    let points: Vec<_> = points.collect();
    Some(Chart {
        lines: lines(values, &points),
        outside: points.iter().filter(|point| point.is_outside).count(),
        points,
        lowest,
        highest,
    })
}

/// Items with one value each, such as a document for each year, are one history, with one line. Otherwise
/// each item has its own line, because a line between two cars would show changes that never happened.
fn lines(values: &[Value], points: &[Point]) -> Vec<Vec<Point>> {
    let mut by_item: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (value, point) in values.iter().zip(points) {
        by_item.entry(&value.item_id).or_default().push(*point);
    }
    let mut lines = match by_item.len() == values.len() {
        true => vec![points.to_vec()],
        false => by_item.into_values().collect(),
    };
    lines.retain(|line| line.len() > 1);
    lines
}

fn ends(numbers: &[f64]) -> Option<(f64, f64)> {
    let least = numbers.iter().copied().reduce(f64::min)?;
    let greatest = numbers.iter().copied().reduce(f64::max)?;
    Some((least, greatest))
}

/// Where each number is from the least, 0, to the greatest, 1, or in the middle if all are the same.
fn places(numbers: &[f64]) -> Option<Vec<f64>> {
    let (least, greatest) = ends(numbers)?;
    // In halves, because the difference of two very large numbers can be infinite.
    let range = greatest / 2.0 - least / 2.0;
    let place = |number: &f64| match range > 0.0 {
        true => (number / 2.0 - least / 2.0) / range,
        false => 0.5,
    };
    Some(numbers.iter().map(place).collect())
}

fn within(size: f64, place: f64) -> f64 {
    let position = MARGIN + place * (size - 2.0 * MARGIN);
    (position * 10.0).round() / 10.0
}

/// A day without a time counts from its start.
fn minutes(measured_at: &str) -> f64 {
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

    fn value(item: &str, day: u32) -> Value {
        Value {
            id: String::new(),
            item_id: item.to_owned(),
            item_title: String::new(),
            key: String::new(),
            label: String::new(),
            unit: String::new(),
            measured_at: format!("2026-01-{day:02}"),
            value: f64::from(day),
            low: None,
            high: None,
            note: None,
        }
    }

    #[test]
    fn a_line_never_joins_items_that_have_their_own_history() {
        // The items of the values, each a day after the other, and how many points each line has.
        for (items, expected) in [
            ("a", &[][..]),
            ("abc", &[3]),
            ("aaa", &[3]),
            ("ababa", &[3, 2]),
            ("aba", &[2]),
        ] {
            let values = items.chars().zip(1..);
            let values: Vec<_> = values
                .map(|(id, day)| value(&id.to_string(), day))
                .collect();
            let chart = chart(&values).unwrap();
            let sizes: Vec<_> = chart.lines.iter().map(Vec::len).collect();
            assert_eq!(sizes, expected, "{items}");
            assert_eq!(chart.points.len(), items.len(), "{items}");
        }
    }

    #[test]
    fn the_limits_themselves_are_normal() {
        for (low, high, expected) in [
            (None, None, None),
            (Some(5.0), Some(5.0), None),
            (Some(5.1), None, Some("below")),
            (Some(1.0), Some(4.9), Some("above")),
        ] {
            let value = Value {
                low,
                high,
                ..value("a", 5)
            };
            assert_eq!(value.outside(), expected, "{low:?} {high:?}");
            let outside = chart(&[value]).unwrap().outside;
            assert_eq!(outside, usize::from(expected.is_some()));
        }
    }
}

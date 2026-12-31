//! Where everything is on the chart of a series, which the template draws.

use std::collections::BTreeMap;

use super::axis::{Scale, dates, label, minutes, percent};
use crate::drawers::values::model::Value;

/// `x` and `y` are percentages of the chart, from its top left corner.
pub struct Point {
    pub x: f64,
    pub y: f64,
    /// In minutes.
    pub time: f64,
    pub value: f64,
    /// The value is outside its limits.
    pub is_outside: bool,
    /// That of its item, from 1, if the items have colors.
    pub color: Option<u8>,
}

pub struct LegendItem {
    pub label: String,
    pub color: u8,
}

/// The normal values.
pub struct Band {
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub top: f64,
    pub height: f64,
}

pub struct Chart {
    /// One for each value, in the same order.
    pub points: Vec<Point>,
    /// The color of each, and the indexes of at least two points.
    pub lines: Vec<(Option<u8>, Vec<usize>)>,
    /// Empty if the items have no colors.
    pub legend: Vec<LegendItem>,
    /// The place of each label of the vertical axis, and its text.
    pub amounts: Vec<(f64, String)>,
    /// The place of each label of the horizontal axis, its `text-anchor` and its text.
    pub dates: Vec<(u8, &'static str, String)>,
    /// Only if all values have the same limits.
    pub band: Option<Band>,
    /// How many values are outside their limits.
    pub outside: usize,
    pub lowest: f64,
    pub highest: f64,
    pub has_many_items: bool,
}

/// None without values.
pub fn chart(values: &[Value]) -> Option<Chart> {
    let numbers: Vec<_> = values.iter().map(|value| value.value).collect();
    let times: Vec<_> = values.iter().map(|one| minutes(&one.measured_at)).collect();
    let (lowest, highest) = ends(&numbers)?;
    let (first, last) = ends(&times)?;
    let scale = Scale::around(lowest, highest);
    let items = values.iter().map(|one| (&one.item_id, &one.item_title));
    let items: BTreeMap<_, _> = items.collect();
    // Not if one line joins all items, or if they are more than the `--color-chart-*` in `app.css`.
    let has_colors = items.len() < values.len() && (2..=6).contains(&items.len());
    // Filtered before they are numbered, because a series can have more items than a `u8` can count.
    let colors = items.keys().filter(|_| has_colors).zip(1..);
    let colors: BTreeMap<_, u8> = colors.collect();
    let points = values.iter().zip(times).map(|(value, time)| Point {
        x: match last > first {
            true => percent((time - first) / (last - first)),
            false => 50.0,
        },
        y: scale.down(value.value),
        time,
        value: value.value,
        is_outside: value.outside().is_some(),
        color: colors.get(&&value.item_id).copied(),
    });
    let points: Vec<_> = points.collect();
    let lines = lines(values).into_iter();
    let legend = colors.iter().map(|(id, color)| LegendItem {
        label: items[*id].clone(),
        color: *color,
    });
    let amounts = scale.amounts().into_iter();
    Some(Chart {
        lines: lines.map(|line| (points[line[0]].color, line)).collect(),
        legend: legend.collect(),
        amounts: amounts.map(|one| (scale.down(one), label(one))).collect(),
        dates: dates(first, last),
        band: band(values, &scale),
        outside: points.iter().filter(|point| point.is_outside).count(),
        points,
        lowest,
        highest,
        has_many_items: items.len() > 1,
    })
}

/// Items with one value each, such as a document for each year, are one history, with one line. Otherwise
/// each item has its own line, because a line between two cars would show changes that never happened.
fn lines(values: &[Value]) -> Vec<Vec<usize>> {
    let mut by_item: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (index, value) in values.iter().enumerate() {
        by_item.entry(&value.item_id).or_default().push(index);
    }
    let mut lines = match by_item.len() == values.len() {
        true => vec![(0..values.len()).collect()],
        false => by_item.into_values().collect(),
    };
    lines.retain(|line| line.len() > 1);
    lines
}

fn band(values: &[Value], scale: &Scale) -> Option<Band> {
    let Value { low, high, .. } = *values.first()?;
    let is_same = values.iter().all(|one| (one.low, one.high) == (low, high));
    // Without limits, or with equal ones, there is nothing to shade.
    if !is_same || low == high {
        return None;
    }
    let place = |limit| scale.down(limit).clamp(0.0, 100.0);
    let (top, bottom) = (high.map_or(0.0, place), low.map_or(100.0, place));
    Some(Band {
        low,
        high,
        top,
        height: percent((bottom - top) / 100.0),
    })
}

fn ends(numbers: &[f64]) -> Option<(f64, f64)> {
    let least = numbers.iter().copied().reduce(f64::min)?;
    let greatest = numbers.iter().copied().reduce(f64::max)?;
    Some((least, greatest))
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
        // The items of the values, each a day after the other, the color and the size of each line, and how many
        // colors the legend has.
        for (items, expected, colors) in [
            ("a", &[][..], 0),
            ("abc", &[(None, 3)], 0),
            ("aaa", &[(None, 3)], 0),
            ("babab", &[(Some(1), 2), (Some(2), 3)], 2),
            ("bab", &[(Some(2), 2)], 2),
            ("abcdeff", &[(Some(6), 2)], 6),
            ("abcdefgg", &[(None, 2)], 0),
        ] {
            let values = items.chars().zip(1..);
            let values: Vec<_> = values
                .map(|(id, day)| value(&id.to_string(), day))
                .collect();
            let chart = chart(&values).unwrap();
            let lines = chart.lines.iter().map(|(color, line)| (*color, line.len()));
            assert_eq!(lines.collect::<Vec<_>>(), expected, "{items}");
            assert_eq!(chart.legend.len(), colors, "{items}");
            let is_colored = |point: &Point| point.color.is_some() == (colors > 0);
            assert!(chart.points.iter().all(is_colored), "{items}");
            assert_eq!(chart.points.len(), items.len(), "{items}");
        }
    }

    #[test]
    fn many_items_have_no_colors() {
        let values: Vec<_> = (0..260).map(|id| value(&id.to_string(), 1)).collect();
        let chart = chart(&values).unwrap();
        assert_eq!(chart.points.len(), 260);
        assert!(chart.points.iter().all(|point| point.color.is_none()));
        assert!(chart.lines.iter().all(|(color, _)| color.is_none()));
        assert!(chart.legend.is_empty());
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

    #[test]
    fn the_band_needs_the_same_limits_everywhere() {
        let limited = |day, low, high| Value {
            low,
            high,
            ..value("a", day)
        };
        // The axis is from 0.6 to 9.4.
        for (low, high, expected) in [
            (None, None, None),
            (Some(5.0), Some(5.0), None),
            (Some(5.0), None, Some((0.0, 50.0))),
            (None, Some(5.0), Some((50.0, 50.0))),
            (Some(-9.0), Some(99.0), Some((0.0, 100.0))),
            (Some(50.0), Some(99.0), Some((0.0, 0.0))),
        ] {
            let values = [limited(9, low, high), limited(1, low, high)];
            let band = chart(&values).unwrap().band;
            let place = band.map(|band| (band.top, band.height));
            assert_eq!(place, expected, "{low:?} {high:?}");
        }
        let mixed = [limited(1, Some(1.0), None), limited(2, Some(2.0), None)];
        assert!(chart(&mixed).unwrap().band.is_none());
    }
}

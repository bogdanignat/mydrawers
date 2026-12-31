//! Where everything is on the chart of a series, which the template draws.

use serde::Serialize;

use super::{
    axis::{Scale, dates, label, minutes, percent},
    lines::{self, LegendItem},
};
use crate::drawers::{chart_spec::ChartKind, values::model::Value};

/// `x` and `y` are percentages of the chart, from its top left corner.
#[derive(Serialize)]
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

/// The normal values.
#[derive(Serialize)]
pub struct Band {
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub top: f64,
    pub height: f64,
}

#[derive(Serialize)]
pub struct Chart {
    /// One for each value, in the same order. `FigureView` has them with their texts.
    #[serde(skip)]
    pub points: Vec<Point>,
    /// The color of each, and the indexes of at least two points. Bars have none.
    pub lines: Vec<(Option<u8>, Vec<usize>)>,
    /// The place of zero, from which the bars go up or down. Only for bars.
    pub baseline: Option<f64>,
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
pub fn chart(values: &[Value], kind: ChartKind) -> Option<Chart> {
    let numbers: Vec<_> = values.iter().map(|value| value.value).collect();
    let times: Vec<_> = values.iter().map(|one| minutes(&one.measured_at)).collect();
    let (lowest, highest) = ends(&numbers)?;
    let (first, last) = ends(&times)?;
    let (scale, lines) = match kind {
        ChartKind::Line => (Scale::around(lowest, highest), lines::of(values)),
        // Without zero, the lengths of the bars would not be in proportion to their values.
        ChartKind::Bar => (Scale::around(lowest.min(0.0), highest.max(0.0)), Vec::new()),
    };
    let legend = lines::legend(values);
    let color_of = |id: &str| legend.iter().find(|one| one.item_id == id);
    let points = values.iter().zip(times).map(|(value, time)| Point {
        x: match last > first {
            true => percent((time - first) / (last - first)),
            false => 50.0,
        },
        y: scale.down(value.value),
        time,
        value: value.value,
        is_outside: value.outside().is_some(),
        color: color_of(&value.item_id).map(|one| one.color),
    });
    let points: Vec<_> = points.collect();
    let lines = lines.into_iter();
    let amounts = scale.amounts().into_iter();
    Some(Chart {
        lines: lines.map(|line| (points[line[0]].color, line)).collect(),
        baseline: (kind == ChartKind::Bar).then(|| scale.down(0.0)),
        legend,
        amounts: amounts.map(|one| (scale.down(one), label(one))).collect(),
        dates: dates(first, last),
        band: band(values, &scale),
        outside: points.iter().filter(|point| point.is_outside).count(),
        points,
        lowest,
        highest,
        has_many_items: values.iter().any(|one| one.item_id != values[0].item_id),
    })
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
pub(super) mod tests {
    use super::*;

    pub fn value(item: &str, day: u32) -> Value {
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
    fn bars_start_from_zero() {
        for (numbers, baseline) in [
            ([100.0, 200.0], 95.45),
            ([-200.0, -100.0], 4.55),
            ([-50.0, 100.0], 65.15),
            ([0.0, 0.0], 50.0),
            ([f64::MIN, f64::MAX], 50.0),
        ] {
            let values = numbers.map(|number| Value {
                value: number,
                ..value("a", 1)
            });
            let bars = chart(&values, ChartKind::Bar).unwrap();
            assert_eq!(bars.baseline, Some(baseline), "{numbers:?}");
            assert!(bars.lines.is_empty());
            for (point, number) in bars.points.iter().zip(numbers) {
                assert!((0.0..=100.0).contains(&point.y), "{numbers:?}");
                assert_eq!(point.y < baseline, number > 0.0, "{numbers:?}");
                assert_eq!(point.y > baseline, number < 0.0, "{numbers:?}");
            }
            let line = chart(&values, ChartKind::Line).unwrap();
            assert!(line.baseline.is_none() && line.lines.len() == 1);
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
            let outside = chart(&[value], ChartKind::Line).unwrap().outside;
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
            let band = chart(&values, ChartKind::Line).unwrap().band;
            let place = band.map(|band| (band.top, band.height));
            assert_eq!(place, expected, "{low:?} {high:?}");
        }
        let mixed = [limited(1, Some(1.0), None), limited(2, Some(2.0), None)];
        assert!(chart(&mixed, ChartKind::Line).unwrap().band.is_none());
    }
}

//! Where the values of a series are on its chart, which the template draws.

use chrono::NaiveDateTime;

use crate::drawers::values::model::Value;

pub const WIDTH: f64 = 600.0;
pub const HEIGHT: f64 = 200.0;
/// So that the points on the edges are drawn whole.
const MARGIN: f64 = 6.0;

pub struct Chart {
    /// One for each value, in the same order.
    pub points: Vec<(f64, f64)>,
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
    let points = across
        .zip(down)
        .map(|(x, y)| (within(WIDTH, x), within(HEIGHT, y)));
    Some(Chart {
        points: points.collect(),
        lowest,
        highest,
    })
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

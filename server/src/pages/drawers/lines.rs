//! How a chart tells its items apart: by their lines and their colors.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::drawers::values::model::Value;

#[derive(Serialize)]
pub struct LegendItem {
    #[serde(skip)]
    pub item_id: String,
    pub label: String,
    pub color: u8,
}

/// The color of each item. Empty if one line joins all items, or if they are more than the `--color-chart-*` in
/// `app.css`.
pub fn legend(values: &[Value]) -> Vec<LegendItem> {
    let items = values.iter().map(|one| (&one.item_id, &one.item_title));
    let items: BTreeMap<_, _> = items.collect();
    if items.len() == values.len() || !(2..=6).contains(&items.len()) {
        return Vec::new();
    }
    let legend = items.into_iter().zip(1..);
    let legend = legend.map(|((id, title), color)| LegendItem {
        item_id: id.clone(),
        label: title.clone(),
        color,
    });
    legend.collect()
}

/// Items with one value each, such as a document for each year, are one history, with one line. Otherwise
/// each item has its own line, because a line between two cars would show changes that never happened.
pub fn of(values: &[Value]) -> Vec<Vec<usize>> {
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

#[cfg(test)]
mod tests {
    use super::super::chart::{Point, chart, tests::value};
    use crate::drawers::chart_spec::ChartKind;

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
            let chart = chart(&values, ChartKind::Line).unwrap();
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
        let chart = chart(&values, ChartKind::Line).unwrap();
        assert_eq!(chart.points.len(), 260);
        assert!(chart.points.iter().all(|point| point.color.is_none()));
        assert!(chart.lines.iter().all(|(color, _)| color.is_none()));
        assert!(chart.legend.is_empty());
    }
}

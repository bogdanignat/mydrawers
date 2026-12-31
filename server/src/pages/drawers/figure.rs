//! A chart with its caption, for `drawers/chart_figure.html`.

use sqlx::SqlitePool;

use super::{
    chart::{self, Chart},
    values::series_address,
};
use crate::drawers::{
    Result,
    chart_spec::ChartKind,
    charts,
    model::{Actor, Drawer},
    values::model::{LatestValues, Series, Value},
};

pub struct Figure {
    pub label: String,
    /// Can be empty.
    pub unit: String,
    pub chart: Chart,
    /// The newest first, at least one.
    pub values: Vec<Value>,
    /// There are also older values.
    pub has_more: bool,
    /// The page also has a table with the values.
    pub has_table: bool,
    /// The page of the series, if this is not it.
    pub series_href: Option<String>,
}

/// For the page of the series. None without values.
pub fn of_series(series: &Series, latest: LatestValues) -> Option<Figure> {
    Some(Figure {
        label: series.label.clone(),
        unit: series.unit.clone(),
        chart: chart::chart(&latest.values, ChartKind::Line)?,
        values: latest.values,
        has_more: latest.has_more,
        has_table: true,
        series_href: None,
    })
}

/// Those that the drawer has chosen, for its page.
pub async fn of_drawer(db: &SqlitePool, actor: &Actor, drawer: &Drawer) -> Result<Vec<Figure>> {
    if drawer.view_spec.charts.is_empty() {
        return Ok(Vec::new());
    }
    let charts = charts::for_drawer(db, actor, &drawer.id).await?.into_iter();
    let figures = charts.filter_map(|one| {
        Some(Figure {
            chart: chart::chart(&one.values, one.kind)?,
            label: one.label,
            unit: one.unit,
            values: one.values,
            has_more: one.has_more,
            has_table: false,
            series_href: one.series.map(|key| series_address(&drawer.id, &key)),
        })
    });
    Ok(figures.collect())
}

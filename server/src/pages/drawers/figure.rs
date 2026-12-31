//! A chart with its caption, for `drawers/chart_figure.html` and for `ui/mcp-apps/chart-view.js`, which shows it
//! in a chat.

use serde::Serialize;
use sqlx::SqlitePool;

use super::{
    chart::{self, Chart, Point},
    values::{about, moment, normal, series_address},
};
use crate::drawers::{
    Result,
    chart_spec::ChartKind,
    charts::{self, DrawerChart},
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
    Ok(charts.filter_map(|one| of_chart(one, &drawer.id)).collect())
}

/// For a chart that the drawer has chosen. None without values.
pub(crate) fn of_chart(chart: DrawerChart, drawer_id: &str) -> Option<Figure> {
    Some(Figure {
        chart: chart::chart(&chart.values, chart.kind)?,
        label: chart.label,
        unit: chart.unit,
        values: chart.values,
        has_more: chart.has_more,
        has_table: false,
        series_href: chart.series.map(|key| series_address(drawer_id, &key)),
    })
}

/// The figure as JSON, with the same texts as on the page.
#[derive(Serialize)]
pub struct FigureView<'a> {
    label: &'a str,
    unit: &'a str,
    kind: ChartKind,
    has_more: bool,
    series_url: Option<String>,
    first_label: String,
    last_label: String,
    /// The limits that all values have, if the chart has a band.
    normal: Option<String>,
    chart: ChartView<'a>,
}

#[derive(Serialize)]
struct ChartView<'a> {
    #[serde(flatten)]
    chart: &'a Chart,
    points: Vec<PointView<'a>>,
}

#[derive(Serialize)]
struct PointView<'a> {
    #[serde(flatten)]
    point: &'a Point,
    about: String,
}

impl Figure {
    pub fn kind(&self) -> ChartKind {
        match self.chart.baseline {
            Some(_) => ChartKind::Bar,
            None => ChartKind::Line,
        }
    }

    pub fn view(&self, public_url: &str) -> FigureView<'_> {
        let (chart, newest) = (&self.chart, &self.values[0]);
        let points = chart.points.iter().zip(&self.values);
        let points = points.map(|(point, value)| PointView {
            point,
            about: about(value, &chart.has_many_items),
        });
        let href = self.series_href.as_ref();
        FigureView {
            label: &self.label,
            unit: &self.unit,
            kind: self.kind(),
            has_more: self.has_more,
            series_url: href.map(|href| format!("{public_url}{href}")),
            first_label: moment(&self.values[self.values.len() - 1].measured_at),
            last_label: moment(&newest.measured_at),
            normal: chart.band.as_ref().and_then(|_| normal(newest)),
            chart: ChartView {
                chart,
                points: points.collect(),
            },
        }
    }
}

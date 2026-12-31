//! What the charts of a drawer show, as its `view_spec` says.

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Result, access,
    chart_spec::{ChartKind, ChartSpec},
    model::{Actor, Drawer},
    repository::{
        charts::{self, DatedField},
        values,
    },
    values::model::Value,
};

/// How many values a chart has at most, the newest ones.
pub const DRAWER_CHART_LIMIT: u32 = 200;

#[derive(Debug)]
pub struct DrawerChart {
    pub label: String,
    /// Empty for a field without a unit.
    pub unit: String,
    pub kind: ChartKind,
    /// The key of the series, if the values are not from a field.
    pub series: Option<String>,
    /// The newest first, at least one.
    pub values: Vec<Value>,
    /// There are also older values between the days of the chart.
    pub has_more: bool,
}

/// In the order of the drawer, without those that have nothing to show.
pub async fn for_drawer(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
) -> Result<Vec<DrawerChart>> {
    // One transaction, so the drawer cannot become private between the queries.
    let mut tx = db.begin().await?;
    let drawer = access::find_drawer(&mut *tx, actor, drawer_id).await?;
    let mut charts = Vec::new();
    for spec in &drawer.view_spec.charts {
        let mut values = values_of(&mut tx, &drawer, spec).await?;
        let has_more = values.len() > DRAWER_CHART_LIMIT as usize;
        values.truncate(DRAWER_CHART_LIMIT as usize);
        let Some(newest) = values.first() else {
            continue;
        };
        charts.push(DrawerChart {
            label: newest.label.clone(),
            unit: newest.unit.clone(),
            kind: spec.kind,
            series: spec.series.clone(),
            values,
            has_more,
        });
    }
    Ok(charts)
}

/// Between the days of the chart, the newest first, with at least one more than the limit if there are others.
async fn values_of(
    tx: &mut SqliteConnection,
    drawer: &Drawer,
    spec: &ChartSpec,
) -> Result<Vec<Value>> {
    let (from, to) = (spec.from.as_deref(), spec.to.as_deref());
    if let Some(key) = &spec.series {
        let limit = DRAWER_CHART_LIMIT + 1;
        // Until its last minute, as in `values::query`.
        let to = to.map(|day| format!("{day}T23:59"));
        let to = to.as_deref();
        return Ok(values::latest(tx, &drawer.id, key, None, from, to, limit).await?);
    }
    let (Some(key), Some(by)) = (&spec.field, &spec.by) else {
        return Ok(Vec::new());
    };
    let mut fields = drawer.view_spec.fields.iter();
    let Some(field) = fields.find(|field| field.key == *key) else {
        return Ok(Vec::new());
    };
    let unit = spec.unit.as_ref().or(field.unit.as_ref());
    let unit = unit.map_or("", String::as_str);
    let rows = charts::dated_fields(tx, &drawer.id, key, by, from, to).await?;
    let values = rows.into_iter().filter_map(|row| {
        Some(Value {
            value: number(&row)?,
            // An item has only one value in the chart.
            id: row.item_id.clone(),
            item_id: row.item_id,
            item_title: row.item_title,
            key: key.clone(),
            label: field.label.clone(),
            unit: unit.to_owned(),
            measured_at: row.measured_at,
            low: None,
            high: None,
            note: None,
        })
    });
    Ok(values.collect())
}

/// By the rule of `FieldKind::Number`. Not a `CAST` in SQL, which would make 0 from a text.
fn number(row: &DatedField) -> Option<f64> {
    let number = row.raw_value.parse().ok()?;
    f64::is_finite(number).then_some(number)
}

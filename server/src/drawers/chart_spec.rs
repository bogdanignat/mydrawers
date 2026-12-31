//! Which charts a drawer shows: of a series of values, or of a number field of its items.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{
    Result, invalid,
    view_spec::{FieldKind, FieldSpec, is_date, is_date_field, is_key},
};
use crate::actor::line;

pub const MAX_CHARTS: usize = 3;

/// Has either `series`, or `field` with `by`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChartSpec {
    /// The key of a series, which may not exist yet.
    pub series: Option<String>,
    /// The key of a number field.
    pub field: Option<String>,
    /// The dates of the values in `field`: the key of a date field, or `due_on`.
    pub by: Option<String>,
    #[serde(default)]
    pub kind: ChartKind,
    /// Only for `field`: a series has its own.
    pub unit: Option<String>,
    /// The first day whose values are shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The last one, with all its values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    #[default]
    Line,
    Bar,
}

/// With their texts trimmed, if all are valid in a drawer with these fields.
pub(super) fn validated(charts: Vec<ChartSpec>, fields: &[FieldSpec]) -> Result<Vec<ChartSpec>> {
    if charts.len() > MAX_CHARTS {
        return Err(invalid("A drawer can have at most 3 charts."));
    }
    let charts = charts.into_iter().map(|chart| chart.validated(fields));
    let charts = charts.collect::<Result<Vec<_>>>()?;
    let sources = charts.iter().map(|one| (&one.series, &one.field, &one.by));
    if sources.collect::<HashSet<_>>().len() < charts.len() {
        return Err(invalid(
            "Two charts cannot show the same series, or the same field by the same date.",
        ));
    }
    Ok(charts)
}

impl ChartSpec {
    fn validated(self, fields: &[FieldSpec]) -> Result<Self> {
        match (&self.series, &self.field) {
            (Some(series), None) => self.check_series(series)?,
            (None, Some(field)) => self.check_field(field, fields)?,
            _ => {
                return Err(invalid(
                    "A chart must have either `series` or `field`, not both.",
                ));
            }
        }
        self.check_days()?;
        let unit = self.unit.map(|unit| {
            line(&unit, 20).ok_or_else(|| {
                invalid("The unit of a chart must have between 1 and 20 characters, on one line.")
            })
        });
        Ok(Self {
            unit: unit.transpose()?,
            ..self
        })
    }

    fn check_series(&self, series: &str) -> Result<()> {
        if !is_key(series) {
            return Err(invalid(
                "The `series` of a chart must have between 1 and 30 characters: a-z, 0-9 and _.",
            ));
        }
        if self.by.is_some() || self.unit.is_some() {
            return Err(invalid(
                "A chart of a series cannot have `by` or `unit`: the series has its own.",
            ));
        }
        Ok(())
    }

    fn check_days(&self) -> Result<()> {
        if !self.from.iter().chain(&self.to).all(|day| is_date(day)) {
            return Err(invalid(
                "The `from` and `to` of a chart must be real days, as YYYY-MM-DD.",
            ));
        }
        if let (Some(from), Some(to)) = (&self.from, &self.to)
            && from > to
        {
            return Err(invalid("The `from` of a chart cannot be after its `to`."));
        }
        Ok(())
    }

    fn check_field(&self, key: &str, fields: &[FieldSpec]) -> Result<()> {
        let is_number = |field: &FieldSpec| field.key == key && field.kind == FieldKind::Number;
        if !fields.iter().any(is_number) {
            return Err(invalid(
                "The `field` of a chart must be the key of a field of the kind `number`.",
            ));
        }
        if !self.by.as_ref().is_some_and(|by| is_date_field(by, fields)) {
            return Err(invalid(
                "A chart of a field needs `by`: `due_on` or the key of a field of the kind `date`.",
            ));
        }
        Ok(())
    }
}

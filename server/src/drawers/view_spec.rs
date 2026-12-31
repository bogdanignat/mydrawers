//! Which fields the items of a drawer have, and how the drawer is shown. It only chooses between
//! what the app can already show, so it never has markup, styles or addresses.

use std::collections::{BTreeMap, HashSet};

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

use super::{
    Error, Result,
    accent::Accent,
    chart_spec::{self, ChartSpec},
    invalid,
    model::Fields,
};
use crate::actor::line;

const MAX_FIELDS: usize = 12;
const MAX_COLUMNS: usize = 6;
const MAX_CHOICES: usize = 10;
/// In `newest_by` and in the `by` of a chart, the date that every item has.
pub(super) const DUE_ON: &str = "due_on";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewSpec {
    pub layout: Layout,
    #[serde(default)]
    pub accent: Accent,
    #[serde(default)]
    pub fields: Vec<FieldSpec>,
    /// The key of a field, as in `badge` and `columns`.
    pub subtitle: Option<String>,
    pub badge: Option<String>,
    /// For the table.
    #[serde(default)]
    pub columns: Vec<String>,
    /// The key of a date field, or `DUE_ON`: the items with the newest dates come first. Without it, the
    /// last changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newest_by: Option<String>,
    /// What the date of an item means, such as `Expires`.
    pub due_label: Option<String>,
    #[serde(default)]
    pub charts: Vec<ChartSpec>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Shelf,
    Table,
    List,
    Gallery,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldSpec {
    pub key: String,
    pub label: String,
    pub kind: FieldKind,
    /// Only for `FieldKind::Choice`.
    #[serde(default)]
    pub choices: Vec<String>,
    /// Of all the values. As `unit_from`, only for `FieldKind::Number`, and never both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The key of the text or choice field that has the unit of each value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_from: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    Text,
    Number,
    Date,
    Choice,
}

impl TryFrom<String> for ViewSpec {
    type Error = serde_json::Error;

    fn try_from(json: String) -> std::result::Result<Self, Self::Error> {
        serde_json::from_str(&json)
    }
}

impl ViewSpec {
    /// With its texts trimmed, if everything in it is valid.
    pub(super) fn validated(self) -> Result<Self> {
        if self.fields.len() > MAX_FIELDS {
            return Err(invalid("A drawer can have at most 12 fields."));
        }
        let fields = self.fields.into_iter().map(FieldSpec::validated);
        let fields = fields.collect::<Result<Vec<_>>>()?;
        let keys: HashSet<_> = fields.iter().map(|field| &field.key).collect();
        if keys.len() < fields.len() {
            return Err(invalid("Two fields cannot have the same key."));
        }
        let has_units = |key: &String| {
            let mut fields = fields.iter().filter(|field| field.key == *key);
            fields.any(|field| matches!(field.kind, FieldKind::Text | FieldKind::Choice))
        };
        let mut units_from = fields.iter().filter_map(|field| field.unit_from.as_ref());
        if !units_from.all(has_units) {
            return Err(invalid(
                "`unit_from` must be the key of a field of the kind `text` or `choice`.",
            ));
        }
        let mut shown = self.subtitle.iter().chain(&self.badge).chain(&self.columns);
        if !shown.all(|key| keys.contains(key)) {
            return Err(invalid(
                "The subtitle, the badge and the columns must be keys of the drawer's fields.",
            ));
        }
        let columns: HashSet<_> = self.columns.iter().collect();
        if self.columns.len() > MAX_COLUMNS || columns.len() < self.columns.len() {
            return Err(invalid("There can be at most 6 columns, all different."));
        }
        let newest_by = self.newest_by.as_ref();
        if !newest_by.is_none_or(|key| is_date_field(key, &fields)) {
            return Err(invalid(
                "`newest_by` must be `due_on` or the key of a field of the kind `date`.",
            ));
        }
        let due_label = self.due_label.map(|label| {
            line(&label, 30).ok_or_else(|| {
                invalid("The due label must have between 1 and 30 characters, on one line.")
            })
        });
        let charts = chart_spec::validated(self.charts, &fields)?;
        Ok(Self {
            fields,
            due_label: due_label.transpose()?,
            charts,
            ..self
        })
    }

    /// `old` with these values, validated. An empty one removes the value, also of a field that the
    /// drawer no longer has.
    pub(super) fn apply(&self, old: &Fields, changes: &BTreeMap<String, String>) -> Result<Fields> {
        let mut new = old.clone();
        for (key, value) in changes {
            let field = self.field(key);
            if value.trim().is_empty() && (field.is_ok() || old.0.contains_key(key)) {
                new.0.remove(key);
                continue;
            }
            let field = field?;
            new.0.insert(key.clone(), field.value(value)?);
        }
        Ok(new)
    }

    pub(super) fn field(&self, key: &str) -> Result<&FieldSpec> {
        let field = self.fields.iter().find(|field| field.key == key);
        field.ok_or_else(|| self.unknown_field())
    }

    fn unknown_field(&self) -> Error {
        let keys: Vec<_> = self.fields.iter().map(|field| &*field.key).collect();
        match keys.is_empty() {
            true => invalid("Unknown field: this drawer has no fields."),
            false => invalid(format!(
                "Unknown field. The fields of this drawer are: {}.",
                keys.join(", ")
            )),
        }
    }
}

impl FieldSpec {
    fn validated(self) -> Result<Self> {
        if !is_key(&self.key) {
            return Err(invalid(
                "The key of a field must have between 1 and 30 characters: a-z, 0-9 and _.",
            ));
        }
        let label = line(&self.label, 40).ok_or_else(|| {
            invalid("The label of a field must have between 1 and 40 characters, on one line.")
        })?;
        let allowed = match self.kind {
            FieldKind::Choice => 1..=MAX_CHOICES,
            _ => 0..=0,
        };
        if !allowed.contains(&self.choices.len()) {
            return Err(invalid(
                "A field of the kind `choice` must have between 1 and 10 choices, and the others none.",
            ));
        }
        let choices: Option<Vec<_>> = self.choices.iter().map(|one| line(one, 40)).collect();
        let choices = choices.filter(|all| all.iter().collect::<HashSet<_>>().len() == all.len());
        let choices = choices.ok_or_else(|| {
            invalid("The choices must be different, each of 1 to 40 characters, on one line.")
        })?;
        if self.kind != FieldKind::Number && (self.unit.is_some() || self.unit_from.is_some()) {
            return Err(invalid(
                "Only a field of the kind `number` can have `unit` or `unit_from`.",
            ));
        }
        if self.unit.is_some() && self.unit_from.is_some() {
            return Err(invalid(
                "A field can have either `unit` or `unit_from`, not both.",
            ));
        }
        let unit = self.unit.map(|unit| {
            line(&unit, 20).ok_or_else(|| {
                invalid("The unit of a field must have between 1 and 20 characters, on one line.")
            })
        });
        Ok(Self {
            label,
            choices,
            unit: unit.transpose()?,
            ..self
        })
    }

    fn value(&self, raw: &str) -> Result<String> {
        let key = &self.key;
        let value = line(raw, 300).ok_or_else(|| {
            invalid(format!(
                "`{key}` can have at most 300 characters, on one line."
            ))
        })?;
        let problem = match self.kind {
            FieldKind::Number if !value.parse().is_ok_and(f64::is_finite) => {
                format!("`{key}` must be a number, such as 12.5.")
            }
            FieldKind::Date if !is_date(&value) => {
                format!("`{key}` must be a real day, as YYYY-MM-DD.")
            }
            FieldKind::Choice if !self.choices.contains(&value) => {
                format!("`{key}` must be one of: {}.", self.choices.join(", "))
            }
            _ => return Ok(value),
        };
        Err(invalid(problem))
    }
}

/// Whether every item can have a date under this key.
pub(super) fn is_date_field(key: &str, fields: &[FieldSpec]) -> bool {
    let mut fields = fields.iter();
    key == DUE_ON || fields.any(|field| field.key == key && field.kind == FieldKind::Date)
}

/// Also for the series of values.
pub(super) fn is_key(raw: &str) -> bool {
    let is_plain = |char| matches!(char, 'a'..='z' | '0'..='9' | '_');
    (1..=30).contains(&raw.len()) && raw.chars().all(is_plain)
}

/// Only in the form `YYYY-MM-DD`, which compares correctly as text: chrono also reads `2026-1-5`.
pub(super) fn is_date(raw: &str) -> bool {
    let date = NaiveDate::parse_from_str(raw, "%Y-%m-%d");
    date.is_ok_and(|date| (1..=9999).contains(&date.year()) && date.to_string() == raw)
}

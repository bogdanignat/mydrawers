//! The filters of the items by the values of their fields, each compared by the kind of its field.

use crate::{
    actor::{fold_search, line},
    drawers::{
        Result,
        decimal::Decimal,
        invalid,
        model::{FieldFilter, Item, ViewSpec},
        view_spec::{DUE_ON, FieldKind, is_date},
    },
};

const MAX_FILTERS: usize = 10;

/// A value of an item, which compares by the kind of its field.
#[derive(Debug, PartialEq, PartialOrd)]
enum Typed {
    Text(String),
    Number(Decimal),
    Day(String),
}

impl Typed {
    /// `None` also for a value from before the field had this kind.
    fn new(kind: FieldKind, raw: &str) -> Option<Self> {
        match kind {
            FieldKind::Text | FieldKind::Choice => {
                line(raw, 300).map(|text| Self::Text(fold_search(&text)))
            }
            FieldKind::Number => number(raw).map(Self::Number),
            FieldKind::Date => is_date(raw).then(|| Self::Day(raw.to_owned())),
        }
    }
}

/// Accepts everything if it has no limits.
#[derive(Debug)]
pub(in crate::drawers) struct Condition {
    kind: FieldKind,
    eq: Option<Typed>,
    min: Option<Typed>,
    max: Option<Typed>,
}

impl Condition {
    pub(super) fn new(
        name: &str,
        kind: FieldKind,
        eq: Option<&str>,
        min: Option<&str>,
        max: Option<&str>,
    ) -> Result<Self> {
        let expected = match kind {
            FieldKind::Text | FieldKind::Choice => "a text of 1 to 300 characters, on one line",
            FieldKind::Number => "a number with at most 6 decimals, such as 12.5",
            FieldKind::Date => "a real day, as YYYY-MM-DD",
        };
        let typed = |raw: Option<&str>| {
            let typed = raw.map(|raw| {
                let typed = Typed::new(kind, raw);
                typed.ok_or_else(|| invalid(format!("Invalid {name}: it must be {expected}.")))
            });
            typed.transpose()
        };
        let (eq, min, max) = (typed(eq)?, typed(min)?, typed(max)?);
        if min.is_some() && max.is_some() && min > max {
            return Err(invalid(format!(
                "Invalid {name}: the first value cannot be after the last one."
            )));
        }
        Ok(Self { kind, eq, min, max })
    }

    pub(super) fn accepts(&self, raw: Option<&str>) -> bool {
        if self.eq.is_none() && self.min.is_none() && self.max.is_none() {
            return true;
        }
        raw.and_then(|raw| Typed::new(self.kind, raw))
            .is_some_and(|value| {
                self.eq.as_ref().is_none_or(|eq| value == *eq)
                    && self.min.as_ref().is_none_or(|min| value >= *min)
                    && self.max.as_ref().is_none_or(|max| value <= *max)
            })
    }
}

pub(super) fn conditions<'a>(
    view_spec: &ViewSpec,
    filters: &'a [FieldFilter],
) -> Result<Vec<(&'a str, Condition)>> {
    if filters.len() > MAX_FILTERS {
        return Err(invalid("There can be at most 10 field filters."));
    }
    let conditions = filters.iter().map(|filter| {
        let (key, kind) = (&*filter.key, view_spec.field(&filter.key)?.kind);
        let (eq, min, max) = (&filter.eq, &filter.min, &filter.max);
        let has_limits = min.is_some() || max.is_some();
        if eq.is_none() && !has_limits {
            return Err(invalid(format!(
                "The filter of `{key}` needs `eq`, `min` or `max`."
            )));
        }
        if has_limits && matches!(kind, FieldKind::Text | FieldKind::Choice) {
            return Err(invalid(format!(
                "The filter of `{key}` can have only `eq`: `min` and `max` are for numbers and dates."
            )));
        }
        let name = format!("filter of `{key}`");
        let (eq, min, max) = (eq.as_deref(), min.as_deref(), max.as_deref());
        Ok((key, Condition::new(&name, kind, eq, min, max)?))
    });
    conditions.collect()
}

/// The only definition of a number here, so that the filters and the totals take the same values.
pub(super) fn number(raw: &str) -> Option<Decimal> {
    Decimal::parse(raw.trim())
}

pub(super) fn value<'a>(item: &'a Item, key: &str) -> Option<&'a str> {
    let value = item.content.fields.0.get(key)?;
    (!value.is_empty()).then_some(value)
}

/// `key` can also be `DUE_ON`.
pub(super) fn date_or_value<'a>(item: &'a Item, key: &str) -> Option<&'a str> {
    match key {
        DUE_ON => item.content.due_on.as_deref(),
        _ => value(item, key),
    }
}

//! Exact totals of a number field, for each unit and group.

use std::collections::BTreeMap;

use super::conditions::{date_or_value, number, value};
use crate::drawers::{
    Result,
    decimal::Decimal,
    invalid,
    model::{Item, ItemQuery, ViewSpec},
    view_spec::{DUE_ON, FieldKind, FieldSpec},
};

/// The answer goes to a chat, and `group_by` can have another value in each item.
const MAX_TOTAL_GROUPS: usize = 100;

#[derive(Debug)]
pub struct Totals {
    /// The key of the field.
    pub field: String,
    /// In the order of the units, then of the groups.
    pub groups: Vec<GroupTotal>,
    /// Whether there were more groups than `MAX_TOTAL_GROUPS`.
    pub groups_truncated: bool,
    /// How many items have a value that could not be added, or one without a unit.
    pub skipped: i64,
}

#[derive(Debug)]
pub struct GroupTotal {
    pub unit: String,
    /// `None` also for the items without a value in `group_by`.
    pub group: Option<String>,
    pub count: i64,
    pub sum: Decimal,
    pub min: Decimal,
    pub max: Decimal,
}

pub(super) fn summed_field<'a>(
    view_spec: &'a ViewSpec,
    query: &ItemQuery,
) -> Result<Option<&'a FieldSpec>> {
    let Some(key) = &query.sum_field else {
        return match query.group_by {
            Some(_) => Err(invalid("`group_by` needs `sum_field`.")),
            None => Ok(None),
        };
    };
    let field = view_spec.field(key)?;
    if field.kind != FieldKind::Number {
        return Err(invalid(
            "`sum_field` must be the key of a field of the kind `number`.",
        ));
    }
    // Otherwise different currencies could be added up without anyone knowing.
    if field.unit.is_none() && field.unit_from.is_none() {
        return Err(invalid(format!(
            "`{key}` cannot be added up: it needs `unit` or `unit_from` in the view_spec of the drawer, \
             which its owner can change."
        )));
    }
    if let Some(group_by) = query.group_by.as_deref().filter(|key| *key != DUE_ON) {
        view_spec.field(group_by)?;
    }
    Ok(Some(field))
}

pub(super) fn add_up(field: &FieldSpec, group_by: Option<&str>, items: &[Item]) -> Totals {
    let mut groups = BTreeMap::new();
    let mut skipped = 0;
    for item in items {
        let Some(raw) = value(item, &field.key) else {
            continue;
        };
        let unit = match &field.unit_from {
            Some(key) => value(item, key),
            None => field.unit.as_deref(),
        };
        let (Some(unit), Some(number)) = (unit, number(raw)) else {
            skipped += 1;
            continue;
        };
        let group = group_by.and_then(|key| date_or_value(item, key));
        let total = groups.entry((unit, group)).or_insert_with(|| GroupTotal {
            unit: unit.to_owned(),
            group: group.map(str::to_owned),
            count: 0,
            sum: Decimal::default(),
            min: number,
            max: number,
        });
        let Some(sum) = total.sum.checked_add(number) else {
            skipped += 1;
            continue;
        };
        total.sum = sum;
        total.count += 1;
        total.min = total.min.min(number);
        total.max = total.max.max(number);
    }
    Totals {
        field: field.key.clone(),
        groups_truncated: groups.len() > MAX_TOTAL_GROUPS,
        groups: groups.into_values().take(MAX_TOTAL_GROUPS).collect(),
        skipped,
    }
}

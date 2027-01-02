//! Finding the items of a drawer by the values of its fields, with exact totals of all that match. A drawer
//! has at most 1000 items, so they are compared here, by the kind of each field.

mod conditions;
mod totals;

use sqlx::SqlitePool;

use super::{
    Result, access, invalid,
    items::{DEFAULT_PAGE, MAX_PAGE, in_folders, words},
    model::{Actor, Item, ItemQuery, ViewSpec},
    repository::items::{self, Wanted},
    view_spec::{DUE_ON, FieldKind, is_date_field},
};
use conditions::{Condition, conditions, date_or_value, value};
pub use totals::{GroupTotal, Totals};
use totals::{add_up, summed_field};

const MAX_OFFSET: u32 = 100_000;

#[derive(Debug)]
pub struct DrawerItemPage {
    pub view_spec: ViewSpec,
    pub items: Vec<Item>,
    pub has_more: bool,
    /// On all pages.
    pub total_matches: i64,
    /// Only with `sum_field`.
    pub totals: Option<Totals>,
}

/// In the order that the drawer has chosen.
pub async fn in_drawer(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    query: &ItemQuery,
) -> Result<DrawerItemPage> {
    let words = words(&query.filter.query)?;
    let days = query.days()?;
    let limit = query.page_size()?;
    // One transaction, so the drawer cannot become private between the queries.
    let mut tx = db.begin().await?;
    let view_spec = access::find_drawer(&mut *tx, actor, drawer_id)
        .await?
        .view_spec;
    let date_field = query.date_field.as_deref().unwrap_or(DUE_ON);
    if !is_date_field(date_field, &view_spec.fields) {
        return Err(invalid(
            "`date_field` must be `due_on` or the key of a field of the kind `date`.",
        ));
    }
    let filters = conditions(&view_spec, &query.field_filters)?;
    let summed = summed_field(&view_spec, query)?;

    let wanted = Wanted {
        words: &words,
        missing_file_text: query.filter.missing_file_text,
        folders: in_folders(&mut tx, drawer_id, query.filter.folder.as_ref()).await?,
        newest_by: view_spec.newest_by.as_deref(),
        // All of them, because the totals are not only of one page.
        limit: u32::MAX,
        offset: 0,
    };
    let mut items = items::matching(&mut *tx, drawer_id, wanted).await?;
    items.retain(|item| {
        let mut filters = filters.iter();
        days.accepts(date_or_value(item, date_field))
            && filters.all(|(key, condition)| condition.accepts(value(item, key)))
    });
    let totals = summed.map(|field| add_up(field, query.group_by.as_deref(), &items));
    let total_matches = items.len();
    let page = items.into_iter().skip(query.filter.offset as usize);
    let items: Vec<_> = page.take(limit as usize).collect();
    Ok(DrawerItemPage {
        has_more: query.filter.offset as usize + items.len() < total_matches,
        view_spec,
        items,
        total_matches: total_matches as i64,
        totals,
    })
}

impl ItemQuery {
    pub(super) fn page_size(&self) -> Result<u32> {
        match self.filter.offset {
            ..=MAX_OFFSET => Ok(self.filter.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE)),
            _ => Err(invalid("The offset can be at most 100000.")),
        }
    }

    pub(super) fn days(&self) -> Result<Condition> {
        let (from, to) = (self.date_from.as_deref(), self.date_to.as_deref());
        Condition::new("`date_from` or `date_to`", FieldKind::Date, None, from, to)
    }
}

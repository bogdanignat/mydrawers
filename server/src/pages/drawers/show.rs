use std::collections::HashMap;

use askama::Template;
use axum::{
    extract::{Query, State, rejection::QueryRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use url::form_urlencoded::Serializer;

use super::{
    Segments, Shell, WebActor, address,
    figure::{self, Figure},
    render, value,
};
use crate::{
    AppState,
    drawers::{
        Error,
        access::{self, Operation},
        files, items,
        model::{Drawer, DrawerFile, Item, ItemFilter},
        service, values,
        view_spec::FieldSpec,
    },
    error::AppError,
};

/// How many items a page has: the most that the service gives at once.
const LIMIT: u32 = 100;
/// How many fields a table has when the drawer does not say which.
const DEFAULT_COLUMNS: usize = 4;
const PREVIEW_FIELDS: usize = 3;

#[derive(Template)]
#[template(path = "drawers/show.html")]
struct DrawerPage {
    shell: Shell,
    drawer: Drawer,
    /// Only the items with these words are shown.
    query: String,
    /// Only on the first page, and not in a search.
    figures: Vec<Figure>,
    items: Vec<Item>,
    /// Of each item, by its id.
    files: HashMap<String, Vec<DrawerFile>>,
    /// Files can be added.
    has_storage: bool,
    /// The first one is 1.
    page: u32,
    has_more: bool,
    /// Some of its items have values.
    has_values: bool,
    /// Why the search was refused.
    error: Option<String>,
    can_trash: bool,
}

/// What the layouts show of an item. Always starts from the fields that the drawer has now, because
/// items keep the values of the removed ones.
impl DrawerPage {
    fn field(&self, key: &str) -> Option<&FieldSpec> {
        let mut fields = self.drawer.view_spec.fields.iter();
        fields.find(|field| field.key == key)
    }

    fn subtitle(&self, item: &Item) -> Option<String> {
        value(item, self.field(self.drawer.view_spec.subtitle.as_ref()?)?)
    }

    fn badge(&self, item: &Item) -> Option<String> {
        value(item, self.field(self.drawer.view_spec.badge.as_ref()?)?)
    }

    fn due(&self, item: &Item) -> Option<String> {
        super::due(&self.drawer.view_spec, item)
    }

    /// Its first picture.
    fn cover(&self, item: &Item) -> Option<&DrawerFile> {
        let mut files = self.files.get(&item.id)?.iter();
        files.find(|file| file.image_type.is_some())
    }

    /// Its first file that is not a picture, such as the book itself.
    fn main_file(&self, item: &Item) -> Option<&DrawerFile> {
        let mut files = self.files.get(&item.id)?.iter();
        files.find(|file| file.image_type.is_none())
    }

    fn columns(&self) -> Vec<&FieldSpec> {
        let view_spec = &self.drawer.view_spec;
        match view_spec.columns.is_empty() {
            true => view_spec.fields.iter().take(DEFAULT_COLUMNS).collect(),
            false => {
                let columns = view_spec.columns.iter();
                columns.filter_map(|key| self.field(key)).collect()
            }
        }
    }

    fn has_dates(&self) -> bool {
        self.items.iter().any(|item| item.content.due_on.is_some())
    }

    /// The labels and the values of the first fields that are not already in the subtitle or the
    /// badge.
    fn preview(&self, item: &Item) -> Vec<(&str, String)> {
        let view_spec = &self.drawer.view_spec;
        let shown = [view_spec.subtitle.as_deref(), view_spec.badge.as_deref()];
        let fields = view_spec.fields.iter();
        let others = fields.filter(|field| !shown.contains(&Some(&*field.key)));
        others
            .filter_map(|field| Some((&*field.label, value(item, field)?)))
            .take(PREVIEW_FIELDS)
            .collect()
    }

    fn newer_url(&self) -> Option<String> {
        (self.page > 1).then(|| self.page_url(self.page - 1))
    }

    fn older_url(&self) -> Option<String> {
        self.has_more.then(|| self.page_url(self.page + 1))
    }

    /// Another page of the same search.
    fn page_url(&self, page: u32) -> String {
        let query = Serializer::new(String::new())
            .extend_pairs((page > 1).then(|| ("page", page.to_string())))
            .extend_pairs((!self.query.is_empty()).then_some(("q", &self.query)))
            .finish();
        let drawer = address(&self.drawer.id);
        match query.as_str() {
            "" => drawer,
            _ => format!("{drawer}?{query}"),
        }
    }
}

#[derive(Deserialize)]
pub struct DrawerQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    page: u32,
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    query: Result<Query<DrawerQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(DrawerQuery { q, page }) = query?;
    let page = page.max(1);
    let drawer = service::read(&state.db, &actor, &id).await?;
    let filter = ItemFilter {
        query: q.trim().to_owned(),
        limit: Some(LIMIT),
        offset: (page - 1).saturating_mul(LIMIT),
        ..ItemFilter::default()
    };
    let (status, items, has_more, error) = match items::list(&state.db, &actor, &id, &filter).await
    {
        Ok(found) => (StatusCode::OK, found.items, found.has_more, None),
        Err(Error::Invalid(error)) => {
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            (status, Vec::new(), false, Some(error))
        }
        Err(error) => return Err(error.into()),
    };
    let ids: Vec<_> = items.iter().map(|item| &*item.id).collect();
    let files = files::list_for_items(&state.db, &actor, &ids).await?;
    let has_values = values::has_any(&state.db, &actor, &id).await?;
    let figures = match filter.query.is_empty() && page == 1 {
        true => figure::of_drawer(&state.db, &actor, &drawer).await?,
        false => Vec::new(),
    };
    let mut shell = Shell::open(&state, &actor.user, &address(&id)).await?;
    shell.custom_drawer = Some((address(&id), drawer.name.clone()));
    let html = render(&DrawerPage {
        shell,
        can_trash: access::check(&actor, &drawer, Operation::Trash).is_ok(),
        drawer,
        query: filter.query,
        figures,
        items,
        files,
        has_storage: state.storage.is_some(),
        page,
        has_more,
        has_values,
        error,
    })?;
    Ok((status, html).into_response())
}

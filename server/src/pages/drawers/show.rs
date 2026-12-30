use std::collections::HashMap;

use askama::Template;
use axum::{
    extract::{Query, State, rejection::QueryRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use super::{Segments, Shell, WebActor, address, render, value};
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

/// The most that the service gives at once.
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
    items: Vec<Item>,
    /// Of each item, by its id.
    files: HashMap<String, Vec<DrawerFile>>,
    /// Files can be added.
    has_storage: bool,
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
}

#[derive(Deserialize)]
pub struct DrawerQuery {
    #[serde(default)]
    q: String,
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    query: Result<Query<DrawerQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(DrawerQuery { q }) = query?;
    let drawer = service::read(&state.db, &actor, &id).await?;
    let filter = ItemFilter {
        query: q.trim().to_owned(),
        limit: Some(LIMIT),
        ..ItemFilter::default()
    };
    let (status, items, has_more, error) = match items::list(&state.db, &actor, &id, &filter).await
    {
        Ok(page) => (StatusCode::OK, page.items, page.has_more, None),
        Err(Error::Invalid(error)) => {
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            (status, Vec::new(), false, Some(error))
        }
        Err(error) => return Err(error.into()),
    };
    let ids: Vec<_> = items.iter().map(|item| &*item.id).collect();
    let files = files::list_for_items(&state.db, &actor, &ids).await?;
    let has_values = values::has_any(&state.db, &actor, &id).await?;
    let mut shell = Shell::open(&state, &actor.user, &address(&id)).await?;
    shell.custom_drawer = Some((address(&id), drawer.name.clone()));
    let page = render(&DrawerPage {
        shell,
        can_trash: access::check(&actor, &drawer, Operation::Trash).is_ok(),
        drawer,
        query: filter.query,
        items,
        files,
        has_storage: state.storage.is_some(),
        has_more,
        has_values,
        error,
    })?;
    Ok((status, page).into_response())
}

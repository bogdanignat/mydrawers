//! The pages of the Drawers module. They show the drawers and their items, and can only delete
//! them; every other change is made from the AI apps.

mod delete;
mod item;
mod show;

use axum::{
    Router,
    http::StatusCode,
    routing::{get, post},
};
use chrono::NaiveDate;
use sqlx::SqlitePool;

use super::{Segments, WebActor, render, shell::Shell};
use crate::{
    AppState,
    drawers::{
        self, items,
        model::{Actor, Drawer, Item, ViewSpec, Visibility},
        service,
        view_spec::{Accent, FieldKind, FieldSpec},
    },
    error::AppError,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/drawers/{id}", get(show::show))
        .route("/drawers/{id}/delete", post(delete::drawer))
        .route("/drawers/{id}/items/{item}", get(item::show))
        .route("/drawers/{id}/items/{item}/delete", post(delete::item))
}

/// Every drawer that the actor sees, with the number of its items.
pub async fn on_dashboard(db: &SqlitePool, actor: &Actor) -> drawers::Result<Vec<(Drawer, i64)>> {
    let counts = items::counts(db, actor).await?;
    let drawers = service::list(db, actor).await?.into_iter();
    let counted = drawers.map(|drawer| {
        let count = counts.get(&drawer.id).copied().unwrap_or_default();
        (drawer, count)
    });
    Ok(counted.collect())
}

pub fn address(drawer_id: &str) -> String {
    format!("/drawers/{drawer_id}")
}

pub fn item_address(item: &Item) -> String {
    format!("/drawers/{}/items/{}", item.drawer_id, item.id)
}

/// On the dashboard, the icon also says that the drawer is shared.
pub fn icon(drawer: &Drawer) -> &'static str {
    match drawer.visibility {
        Visibility::Private => "drawer",
        Visibility::Shared => "shared",
    }
}

/// The name of a `drawer` color in `app.css`.
pub fn accent(drawer: &Drawer) -> &'static str {
    match drawer.view_spec.accent {
        Accent::Slate => "slate",
        Accent::Amber => "amber",
        Accent::Emerald => "emerald",
        Accent::Sky => "sky",
        Accent::Rose => "rose",
        Accent::Violet => "violet",
    }
}

/// What the item has in a field of its drawer.
pub fn value(item: &Item, field: &FieldSpec) -> Option<String> {
    let value = item.content.fields.0.get(&field.key)?;
    Some(match field.kind {
        FieldKind::Date => day(value),
        _ => value.clone(),
    })
}

pub fn due_label(view_spec: &ViewSpec) -> &str {
    view_spec.due_label.as_deref().unwrap_or("Due")
}

/// The date of an item and what it means, such as `Expires 4 Jan 2027`.
fn due(view_spec: &ViewSpec, item: &Item) -> Option<String> {
    let date = item.content.due_on.as_ref()?;
    Some(format!("{} {}", due_label(view_spec), day(date)))
}

/// A date as people read it. What is not one stays as it is, because a field can become a date after
/// it was filled in.
pub fn day(date: &str) -> String {
    match date.parse::<NaiveDate>() {
        Ok(day) => day.format("%-d %b %Y").to_string(),
        Err(_) => date.to_owned(),
    }
}

impl From<drawers::Error> for AppError {
    fn from(error: drawers::Error) -> Self {
        use drawers::Error::*;
        match error {
            NotFound(_) => Self::NotFound,
            Forbidden => Self::Forbidden,
            Conflict { .. } => Self::Refused(StatusCode::CONFLICT, error.to_string()),
            Invalid(_) => Self::Refused(StatusCode::UNPROCESSABLE_ENTITY, error.to_string()),
            At { error, .. } => Self::from(*error),
            Internal(error) => Self::Internal(error),
        }
    }
}

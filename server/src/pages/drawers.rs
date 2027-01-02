//! The pages of the Drawers module. They show the drawers and their items, and can only move them to
//! the trash and back, delete what is there, add files and comments, and keep the items in folders; every
//! other change is made from the AI apps.

mod axis;
mod chart;
pub mod comments;
mod delete;
pub(crate) mod figure;
pub mod files;
mod folders;
mod history;
mod item;
mod lines;
mod show;
mod slots;
pub mod trash;
mod values;

use std::time::Duration;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::StatusCode,
    middleware::{from_extractor_with_state, from_fn_with_state, map_request_with_state},
    routing::{get, post},
};
use chrono::NaiveDate;
use sqlx::SqlitePool;

use super::{
    Segments, WebActor,
    folder_tree::{self, FolderRow},
    render,
    shell::Shell,
};
use crate::{
    AppState,
    auth::extract::CurrentUser,
    body,
    drawers::{
        self, FileError,
        accent::Accent,
        items,
        model::{Actor, Drawer, Item, ViewSpec, Visibility},
        service,
        view_spec::{FieldKind, FieldSpec},
    },
    error::AppError,
};

/// How much an upload can have, and how long it can take. One file of the largest size, then several
/// together, each with what the form adds to it.
const ONE_FILE: (usize, Duration) = (26 * 1024 * 1024, Duration::from_secs(120));
const MORE_FILES: (usize, Duration) = (55 * 1024 * 1024, Duration::from_secs(180));

/// The forms that send files.
pub fn upload_routes(state: AppState) -> Router<AppState> {
    let add = post(files::add).route_layer(map_request_with_state(ONE_FILE, body::read_within));
    let add_items = post(files::add_items);
    let add_items = add_items.route_layer(map_request_with_state(MORE_FILES, body::read_within));
    Router::new()
        .route("/drawers/{id}/items/{item}/files", add)
        .route("/drawers/{id}/files", add_items)
        // The body is already read, within the limits above.
        .route_layer(DefaultBodyLimit::disable())
        // Before the body is read, but after the check below: strangers take no slot.
        .route_layer(from_fn_with_state(state.clone(), slots::take_for_upload))
        // Strangers must not make the server wait for so much. The handlers check the user again.
        .route_layer(from_extractor_with_state::<CurrentUser, _>(state))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/drawers/{id}", get(show::show))
        .route("/drawers/{id}/values", get(values::show))
        .route(
            "/drawers/{id}/folders",
            get(folders::list).post(folders::create),
        )
        .route("/drawers/{id}/folders/{folder}", get(folders::show))
        .route(
            "/drawers/{id}/folders/{folder}/rename",
            post(folders::rename),
        )
        .route(
            "/drawers/{id}/folders/{folder}/move",
            post(folders::move_to),
        )
        .route(
            "/drawers/{id}/folders/{folder}/delete",
            post(folders::delete),
        )
        .route(trash::PATH, get(trash::list))
        .route("/drawers/{id}/trash", post(trash::put_drawer))
        .route("/drawers/{id}/restore", post(trash::restore_drawer))
        .route("/drawers/{id}/delete", post(delete::drawer))
        .route("/drawers/{id}/items/{item}", get(item::show))
        .route("/drawers/{id}/items/{item}/folder", post(item::move_to))
        .route("/drawers/{id}/items/{item}/trash", post(trash::put_item))
        .route(
            "/drawers/{id}/items/{item}/restore",
            post(trash::restore_item),
        )
        .route("/drawers/{id}/items/{item}/delete", post(delete::item))
        .route(
            "/drawers/{id}/items/{item}/files/{file}/delete",
            post(delete::file),
        )
        .route("/files/{id}", get(files::download))
        .route("/files/{id}/image", get(files::image))
        .route("/files/{id}/pdf", get(files::pdf))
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

/// What is directly in this folder or, without one, at the top level of the drawer.
fn folder_address(drawer_id: &str, folder_id: Option<&str>) -> String {
    let drawer = address(drawer_id);
    match folder_id {
        Some(id) => format!("{drawer}?folder={id}"),
        None => drawer,
    }
}

/// The folders of a drawer, in the order of the tree.
async fn folder_rows(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
) -> drawers::Result<Vec<FolderRow>> {
    let folders = drawers::folders::list(db, actor, drawer_id).await?;
    Ok(folder_tree::rows(&folders))
}

pub fn item_address(item: &Item) -> String {
    format!("/drawers/{}/items/{}", item.drawer_id, item.id)
}

/// With everyone or only with some members.
pub fn is_shared(drawer: &Drawer) -> bool {
    drawer.visibility == Visibility::Shared || !drawer.members.0.is_empty()
}

/// On the dashboard, the icon also says that the drawer is shared.
pub fn icon(drawer: &Drawer) -> &'static str {
    match is_shared(drawer) {
        true => "shared",
        false => "drawer",
    }
}

/// What the front of a drawer looks like.
pub enum Front {
    /// One of the `drawer` colors in `app.css`.
    Named(String),
    /// The user's own color, as `#rrggbb`.
    Custom { fill: String, is_dark: bool },
}

pub fn front(drawer: &Drawer) -> Front {
    let accent = drawer.view_spec.accent;
    match accent {
        Accent::Custom(color) => Front::Custom {
            fill: accent.to_string(),
            is_dark: is_dark(color),
        },
        named => Front::Named(named.to_string()),
    }
}

/// Whether `on-dark` is easier to see on the color than `on-light`, by its relative luminance.
fn is_dark(color: [u8; 3]) -> bool {
    let [red, green, blue] = color.map(|part| (f64::from(part) / 255.0).powf(2.2));
    0.2126 * red + 0.7152 * green + 0.0722 * blue < 0.2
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

impl From<FileError> for AppError {
    fn from(error: FileError) -> Self {
        let status = match error {
            FileError::StorageUnavailable => StatusCode::SERVICE_UNAVAILABLE,
            FileError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            FileError::Other(error) => return error.into(),
        };
        Self::Refused(status, error.to_string())
    }
}

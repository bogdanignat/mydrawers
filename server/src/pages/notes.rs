//! The pages of the Notes module. The services decide what the user may see and do.

mod edit;
mod files;
pub mod folder_tree;
mod folders;
mod history;
pub mod links;
mod list;
mod note_form;
mod read;
mod search;
mod trash;

use axum::{
    Router,
    extract::{FromRequestParts, Path},
    http::request::Parts,
    middleware,
    routing::{get, post},
};
use serde::de::DeserializeOwned;

use crate::{
    AppState,
    auth::extract::CurrentUser,
    body,
    error::AppError,
    notes::{
        access::{self, Operation},
        model::{Actor, ActorKind, NoteInfo},
    },
};

/// Enough for the longest content when all of it is line breaks, each sent as `%0D%0A`.
/// Axum's own limit for a form is the same.
const EDITOR_LIMIT: usize = 2 * 1024 * 1024;

/// The pages with the text of a note in their form.
pub fn editor_routes() -> Router<AppState> {
    Router::new()
        .route("/notes/new", get(edit::new).post(edit::create))
        .route("/notes/{id}/edit", get(edit::show).post(edit::save))
        .route_layer(middleware::map_request_with_state(EDITOR_LIMIT, body::read))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list::show))
        .route("/search", get(search::show))
        .route("/export", get(files::export))
        .route("/notes/{id}", get(read::show))
        .route("/notes/{id}/download", get(files::download))
        .route("/notes/{id}/share", post(read::share))
        .route("/notes/{id}/unshare", post(read::unshare))
        .route("/notes/{id}/move", post(read::move_to))
        .route("/notes/{id}/trash", post(trash::put))
        .route("/notes/{id}/history", get(history::list))
        .route("/notes/{id}/history/{version}", get(history::show))
        .route(
            "/notes/{id}/history/{version}/restore",
            post(history::restore),
        )
        .route("/folders", get(folders::list).post(folders::create))
        .route("/folders/{id}", get(folders::show))
        .route("/folders/{id}/rename", post(folders::rename))
        .route("/folders/{id}/move", post(folders::move_to))
        .route("/folders/{id}/delete", post(folders::delete))
        .route("/trash", get(trash::list))
        .route("/trash/empty", post(trash::empty))
        .route("/trash/{id}/restore", post(trash::restore))
        .route("/trash/{id}/delete", post(trash::purge))
}

/// The signed-in user, as the notes services know him.
pub struct WebActor(Actor);

impl FromRequestParts<AppState> for WebActor {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let CurrentUser(user) = CurrentUser::from_request_parts(parts, state).await?;
        Ok(Self(Actor {
            kind: ActorKind::User,
            label: user.name.clone(),
            user,
        }))
    }
}

/// The variable parts of the path; an address that cannot be read does not exist.
pub struct Segments<T>(T);

impl<T: DeserializeOwned + Send> FromRequestParts<AppState> for Segments<T> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        match Path::from_request_parts(parts, state).await {
            Ok(Path(segments)) => Ok(Self(segments)),
            Err(_) => Err(AppError::NotFound),
        }
    }
}

/// Buttons are shown only for what the service would accept.
fn allows(actor: &Actor, note: &NoteInfo, operation: Operation) -> bool {
    access::check(actor, note, operation).is_ok()
}

/// The value of a folder `<select>`, where the empty option means no folder.
fn chosen(folder_id: &str) -> Option<&str> {
    Some(folder_id).filter(|id| !id.is_empty())
}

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
    Router, middleware,
    routing::{get, post},
};
use sqlx::SqlitePool;

use super::{Segments, WebActor};
use crate::{
    AppState,
    auth::extract::CurrentUser,
    body,
    notes::{
        self,
        access::{self, Operation},
        model::{Actor, NoteInfo},
    },
};
use folder_tree::FolderRow;

/// Enough for the longest content when all of it is line breaks, each sent as `%0D%0A`.
/// Axum's own limit for a form is the same.
const EDITOR_LIMIT: usize = 2 * 1024 * 1024;

/// The pages with the text of a note in their form.
pub fn editor_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/notes/new", get(edit::new).post(edit::create))
        .route("/notes/{id}/edit", get(edit::show).post(edit::save))
        .route_layer(middleware::map_request_with_state(EDITOR_LIMIT, body::read))
        // Strangers must not make the server wait for so much. The handlers check the user again.
        .route_layer(middleware::from_extractor_with_state::<CurrentUser, _>(
            state,
        ))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(links::NOTES, get(list::show))
        .route("/search", get(search::show))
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

/// The user's folders, in the order of the tree.
async fn folder_rows(db: &SqlitePool, actor: &Actor) -> notes::Result<Vec<FolderRow>> {
    let folders = notes::folders::list(db, actor).await?;
    Ok(folder_tree::rows(&folders))
}

/// Buttons are shown only for what the service would accept.
fn allows(actor: &Actor, note: &NoteInfo, operation: Operation) -> bool {
    access::check(actor, note, operation).is_ok()
}

/// The value of a folder `<select>`, where the empty option means no folder.
fn chosen(folder_id: &str) -> Option<&str> {
    Some(folder_id).filter(|id| !id.is_empty())
}

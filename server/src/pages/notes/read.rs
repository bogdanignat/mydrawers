use askama::Template;
use axum::{
    extract::{Form, State, rejection::FormRejection},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use sqlx::SqlitePool;

use super::{
    Segments, WebActor, allows, chosen, folder_rows, folder_tree::FolderRow, links::NOTES,
};
use crate::{
    AppState,
    error::AppError,
    markdown::{self, SafeHtml},
    notes::{
        Error,
        access::Operation,
        model::{Actor, NoteInfo, Visibility},
        service,
    },
    pages::{render, shell::Shell},
};

#[derive(Template)]
#[template(path = "notes/read.html")]
struct ReadPage {
    shell: Shell,
    folders: Vec<FolderRow>,
    content: SafeHtml,
    can_share: bool,
    can_unshare: bool,
    can_move: bool,
    can_trash: bool,
    note: NoteInfo,
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    let note = service::read(&state.db, &actor, &id).await?;
    let is_shared = note.info.visibility == Visibility::Shared;
    render(&ReadPage {
        shell: Shell::open(&state, &actor.user, NOTES).await?,
        folders: folder_rows(&state.db, &actor).await?,
        content: markdown::render_in_background(note.content_md).await?,
        can_share: !is_shared && allows(&actor, &note.info, Operation::Share),
        can_unshare: is_shared && allows(&actor, &note.info, Operation::Unshare),
        can_move: allows(&actor, &note.info, Operation::Move),
        can_trash: allows(&actor, &note.info, Operation::Trash),
        note: note.info,
    })
}

pub async fn share(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    set_visibility(&state.db, &actor, &id, Visibility::Shared).await
}

pub async fn unshare(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    set_visibility(&state.db, &actor, &id, Visibility::Private).await
}

async fn set_visibility(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    visibility: Visibility,
) -> Result<Response, AppError> {
    service::set_visibility(db, actor, id, visibility).await?;
    match service::read(db, actor, id).await {
        Ok(note) => Ok(back_to(&note.info)),
        // An admin no longer sees the note that he made private.
        Err(Error::NotFound) => Ok(Redirect::to(NOTES).into_response()),
        Err(error) => Err(error.into()),
    }
}

#[derive(Deserialize)]
pub struct MoveForm {
    folder: String,
}

pub async fn move_to(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    form: Result<Form<MoveForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let note = service::move_to(&state.db, &actor, &id, chosen(&form.folder)).await?;
    Ok(back_to(&note.info))
}

pub fn back_to(note: &NoteInfo) -> Response {
    Redirect::to(&format!("/notes/{}", note.id)).into_response()
}

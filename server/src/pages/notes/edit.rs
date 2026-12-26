use askama::Template;
use axum::{
    extract::{
        Form, Query, State,
        rejection::{FormRejection, QueryRejection},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use super::{Segments, WebActor, allows, chosen, note_form::NoteForm, read::back_to};
use crate::{
    AppState,
    error::AppError,
    notes::{
        Error,
        access::Operation,
        model::{Actor, ContentUpdate, NewNote, Note, NoteUpdate, Visibility},
        service,
    },
    pages::{render, shell::Shell},
};

#[derive(Template)]
#[template(path = "notes/edit.html")]
struct EditPage {
    shell: Shell,
    form: NoteForm,
    /// `None` for a note that does not exist yet.
    note_id: Option<String>,
    error: Option<String>,
    /// What someone else saved in the meantime.
    current: Option<Note>,
}

#[derive(Deserialize)]
pub struct NewQuery {
    #[serde(default)]
    folder: String,
}

pub async fn new(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    query: Result<Query<NewQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) = query?;
    render(&EditPage {
        shell: Shell::load(&state.db, &actor, "").await?,
        form: NoteForm {
            folder: Some(query.folder),
            ..NoteForm::default()
        },
        note_id: None,
        error: None,
        current: None,
    })
}

pub async fn create(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    form: Result<Form<NoteForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let note = NewNote {
        title: form.title.clone(),
        content_md: form.content(),
        folder_id: form.folder.as_deref().and_then(chosen).map(str::to_owned),
        visibility: Visibility::Private,
        tags: form.tags(),
    };
    let error = match service::create(&state.db, &actor, note).await {
        Ok(note) => return Ok(back_to(&note.info)),
        Err(Error::NotFound) => "This folder does not exist anymore.",
        Err(Error::Invalid(error)) => error,
        Err(error) => return Err(error.into()),
    };
    let status = StatusCode::UNPROCESSABLE_ENTITY;
    refuse(&state, &actor, status, form, None, error).await
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    let note = service::read(&state.db, &actor, &id).await?;
    let has_folder = allows(&actor, &note.info, Operation::Move);
    render(&EditPage {
        shell: Shell::load(&state.db, &actor, "").await?,
        form: NoteForm {
            tags: note.info.tags().join(", "),
            title: note.info.title,
            content: note.content_md,
            folder: has_folder.then(|| note.info.folder_id.unwrap_or_default()),
            expected_version: note.info.version,
        },
        note_id: Some(note.info.id),
        error: None,
        current: None,
    })
}

pub async fn save(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    form: Result<Form<NoteForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(mut form) = form?;
    let update = NoteUpdate {
        title: Some(form.title.clone()),
        content: Some(ContentUpdate::Whole(form.content())),
        tags: Some(form.tags()),
    };
    let updated = service::update(&state.db, &actor, &id, form.expected_version, update).await;
    let note = match updated {
        Ok(note) => note,
        Err(Error::Conflict { .. }) => return conflict(&state, &actor, &id, form).await,
        Err(Error::Invalid(error)) => {
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            return refuse(&state, &actor, status, form, Some(id), error).await;
        }
        Err(Error::NotFound) => return gone(&state, &actor, form).await,
        Err(error) => return Err(error.into()),
    };
    let Some(folder) = &form.folder else {
        return Ok(back_to(&note.info));
    };
    match service::move_to(&state.db, &actor, &id, chosen(folder)).await {
        Ok(note) => Ok(back_to(&note.info)),
        Err(Error::NotFound) => {
            form.expected_version = note.info.version;
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            let error = "The text was saved, but this folder does not exist anymore.";
            refuse(&state, &actor, status, form, Some(id), error).await
        }
        Err(error) => Err(error.into()),
    }
}

/// Shows both versions; saving again replaces the one shown as current.
async fn conflict(
    state: &AppState,
    actor: &Actor,
    id: &str,
    mut form: NoteForm,
) -> Result<Response, AppError> {
    let current = match service::read(&state.db, actor, id).await {
        Ok(current) => current,
        Err(Error::NotFound) => return gone(state, actor, form).await,
        Err(error) => return Err(error.into()),
    };
    form.expected_version = current.info.version;
    let page = render(&EditPage {
        shell: Shell::load(&state.db, actor, "").await?,
        form,
        note_id: Some(current.info.id.clone()),
        error: Some("Your changes are not saved: the note was changed in the meantime.".to_owned()),
        current: Some(current),
    })?;
    Ok((StatusCode::CONFLICT, page).into_response())
}

/// The note was deleted or made private while it was being edited, but the text is the user's.
async fn gone(state: &AppState, actor: &Actor, form: NoteForm) -> Result<Response, AppError> {
    let form = NoteForm {
        folder: Some(String::new()),
        ..form
    };
    let error = "This note does not exist. You can save your text as a new note.";
    refuse(state, actor, StatusCode::NOT_FOUND, form, None, error).await
}

async fn refuse(
    state: &AppState,
    actor: &Actor,
    status: StatusCode,
    form: NoteForm,
    note_id: Option<String>,
    error: &str,
) -> Result<Response, AppError> {
    let page = render(&EditPage {
        shell: Shell::load(&state.db, actor, "").await?,
        form,
        note_id,
        error: Some(error.to_owned()),
        current: None,
    })?;
    Ok((status, page).into_response())
}

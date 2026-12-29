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

use super::{
    Segments, WebActor, allows, chosen, folder_rows, folder_tree::FolderRow, links::NOTES,
    note_form::NoteForm, read::back_to,
};
use crate::{
    AppState,
    error::AppError,
    notes::{
        self, Error,
        access::Operation,
        model::{Actor, Note},
        service,
    },
    pages::{render, shell::Shell},
};

#[derive(Template)]
#[template(path = "notes/edit.html")]
struct EditPage {
    shell: Shell,
    folders: Vec<FolderRow>,
    form: NoteForm,
    /// `None` for a note that does not exist yet.
    note_id: Option<String>,
    error: Option<String>,
    /// What someone else saved in the meantime.
    current: Option<Note>,
    /// Where the note is now, if the owner has to know.
    current_folder: Option<String>,
}

/// Typing in the search field must not replace a form with unsaved text.
async fn shell(state: &AppState, actor: &Actor) -> notes::Result<Shell> {
    let shell = Shell::open(state, &actor.user, NOTES).await?;
    Ok(Shell {
        live_search: false,
        ..shell
    })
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
        shell: shell(&state, &actor).await?,
        folders: folder_rows(&state.db, &actor).await?,
        form: NoteForm {
            folder: Some(query.folder),
            ..NoteForm::default()
        },
        note_id: None,
        error: None,
        current: None,
        current_folder: None,
    })
}

pub async fn create(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    form: Result<Form<NoteForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let created = match form.new_note() {
        Ok(note) => service::create(&state.db, &actor, note).await,
        Err(error) => Err(error),
    };
    let error = match created {
        Ok(note) => return Ok(back_to(&note.info)),
        Err(Error::NotFound) => "This drawer does not exist anymore.",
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
    let folder = note.info.folder_id.clone().unwrap_or_default();
    render(&EditPage {
        shell: shell(&state, &actor).await?,
        folders: folder_rows(&state.db, &actor).await?,
        form: NoteForm {
            tags: note.info.tags().join(", "),
            title: note.info.title,
            content: note.content_md,
            folder: has_folder.then(|| folder.clone()),
            original_folder: folder,
            expected_version: note.info.version,
        },
        note_id: Some(note.info.id),
        error: None,
        current: None,
        current_folder: None,
    })
}

pub async fn save(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    form: Result<Form<NoteForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let folder = form.folder.as_deref().map(chosen);
    let saved = match form.update() {
        Ok(update) => {
            let expected = form.expected_version;
            service::save(&state.db, &actor, &id, expected, update, folder).await
        }
        Err(error) => Err(error),
    };
    let error = match saved {
        Ok(note) => return Ok(back_to(&note.info)),
        Err(Error::Conflict { .. }) => return conflict(&state, &actor, &id, form).await,
        Err(Error::Invalid(error)) => error,
        // Either the note or the folder.
        Err(Error::NotFound) => match service::read(&state.db, &actor, &id).await {
            Ok(_) => "This drawer does not exist anymore.",
            Err(Error::NotFound) => return gone(&state, &actor, form).await,
            Err(error) => return Err(error.into()),
        },
        Err(error) => return Err(error.into()),
    };
    let status = StatusCode::UNPROCESSABLE_ENTITY;
    refuse(&state, &actor, status, form, Some(id), error).await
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
    let folders = folder_rows(&state.db, actor).await?;
    let folder_id = current.info.folder_id.as_deref().unwrap_or_default();
    let tell_folder = allows(actor, &current.info, Operation::Move) && form.follow_move(folder_id);
    let current_folder = tell_folder.then(|| {
        let folder = folders.iter().find(|folder| folder.id == folder_id);
        folder.map_or("none".to_owned(), |folder| folder.path.clone())
    });
    let page = render(&EditPage {
        shell: shell(state, actor).await?,
        folders,
        form,
        note_id: Some(current.info.id.clone()),
        error: Some("Your changes are not saved: the note was changed in the meantime.".to_owned()),
        current: Some(current),
        current_folder,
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
        shell: shell(state, actor).await?,
        folders: folder_rows(&state.db, actor).await?,
        form,
        note_id,
        error: Some(error.to_owned()),
        current: None,
        current_folder: None,
    })?;
    Ok((status, page).into_response())
}

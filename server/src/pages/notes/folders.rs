use std::collections::HashMap;

use askama::Template;
use axum::{
    extract::{Form, State, rejection::FormRejection},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use super::{
    Segments, WebActor, chosen, folder_rows,
    folder_tree::{self, FolderRow},
};
use crate::{
    AppState,
    error::AppError,
    notes::{self, Error, folders, model::Actor},
    pages::{render, shell::Shell},
};

const PATH: &str = "/folders";

#[derive(Template)]
#[template(path = "notes/folders.html")]
struct FoldersPage {
    shell: Shell,
    folders: Vec<FolderRow>,
    /// How many notes are in a folder, by its id.
    counts: HashMap<String, i64>,
    /// What the user typed for the new folder.
    form: CreateForm,
    error: Option<&'static str>,
}

#[derive(Template)]
#[template(path = "notes/folder.html")]
struct FolderPage {
    shell: Shell,
    folders: Vec<FolderRow>,
    id: String,
    path: String,
    name: String,
    parent_id: Option<String>,
    error: Option<&'static str>,
}

impl FolderPage {
    fn possible_parents(&self) -> Vec<&FolderRow> {
        folder_tree::outside(&self.folders, &self.id)
    }
}

#[derive(Default, Deserialize)]
pub struct CreateForm {
    name: String,
    parent: String,
}

#[derive(Deserialize)]
pub struct RenameForm {
    name: String,
}

#[derive(Deserialize)]
pub struct MoveForm {
    parent: String,
}

pub async fn list(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
) -> Result<Response, AppError> {
    render(&FoldersPage {
        shell: Shell::open(&state, &actor.user, PATH).await?,
        folders: folder_rows(&state.db, &actor).await?,
        counts: folders::note_counts(&state.db, &actor).await?,
        form: CreateForm::default(),
        error: None,
    })
}

pub async fn create(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    form: Result<Form<CreateForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    match folders::create(&state.db, &actor, chosen(&form.parent), &form.name).await {
        Ok(_) => Ok(Redirect::to(PATH).into_response()),
        Err(Error::Invalid(error)) => {
            let page = render(&FoldersPage {
                shell: Shell::open(&state, &actor.user, PATH).await?,
                folders: folder_rows(&state.db, &actor).await?,
                counts: folders::note_counts(&state.db, &actor).await?,
                form,
                error: Some(error),
            })?;
            Ok((StatusCode::UNPROCESSABLE_ENTITY, page).into_response())
        }
        Err(error) => Err(error.into()),
    }
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    page(&state, &actor, &id, None).await
}

pub async fn rename(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    form: Result<Form<RenameForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let renamed = folders::rename(&state.db, &actor, &id, &form.name).await;
    finish(&state, &actor, &id, renamed).await
}

pub async fn move_to(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    form: Result<Form<MoveForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let moved = folders::move_to(&state.db, &actor, &id, chosen(&form.parent)).await;
    finish(&state, &actor, &id, moved).await
}

pub async fn delete(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    let deleted = folders::delete(&state.db, &actor, &id).await;
    finish(&state, &actor, &id, deleted).await
}

/// Back to the list, or to the folder's page with the reason why nothing was changed.
async fn finish<T>(
    state: &AppState,
    actor: &Actor,
    id: &str,
    result: notes::Result<T>,
) -> Result<Response, AppError> {
    match result {
        Ok(_) => Ok(Redirect::to(PATH).into_response()),
        Err(Error::Invalid(error)) => {
            let page = page(state, actor, id, Some(error)).await?;
            Ok((StatusCode::UNPROCESSABLE_ENTITY, page).into_response())
        }
        Err(error) => Err(error.into()),
    }
}

async fn page(
    state: &AppState,
    actor: &Actor,
    id: &str,
    error: Option<&'static str>,
) -> Result<Response, AppError> {
    let folders = folder_rows(&state.db, actor).await?;
    let folder = folders.iter().find(|folder| folder.id == id);
    let folder = folder.ok_or(AppError::NotFound)?;
    render(&FolderPage {
        id: folder.id.clone(),
        path: folder.path.clone(),
        name: folder.name.clone(),
        parent_id: folder.parent_id.clone(),
        error,
        shell: Shell::open(state, &actor.user, PATH).await?,
        folders,
    })
}

//! Adding, renaming, moving and deleting the folders of a drawer.

use std::collections::HashMap;

use askama::Template;
use axum::{
    extract::{Form, State, rejection::FormRejection},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};

use super::{Segments, Shell, WebActor, address, folder_rows, render};
use crate::{
    AppState,
    drawers::{
        self, Error, folders,
        model::{Actor, Drawer},
        service,
    },
    error::AppError,
    pages::folder_tree::{self, CreateForm, FolderRow, MoveForm, RenameForm, chosen},
};

#[derive(Template)]
#[template(path = "drawers/folders.html")]
struct FoldersPage {
    shell: Shell,
    drawer: Drawer,
    folders: Vec<FolderRow>,
    /// How many items are in a folder, by its id.
    counts: HashMap<String, i64>,
    /// What the user typed for the new folder.
    form: CreateForm,
    error: Option<String>,
}

#[derive(Template)]
#[template(path = "drawers/folder.html")]
struct FolderPage {
    shell: Shell,
    drawer_id: String,
    folders: Vec<FolderRow>,
    id: String,
    path: String,
    name: String,
    parent_id: Option<String>,
    error: Option<String>,
}

impl FolderPage {
    fn possible_parents(&self) -> Vec<&FolderRow> {
        folder_tree::outside(&self.folders, &self.id)
    }
}

pub async fn list(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(drawer_id): Segments<String>,
) -> Result<Response, AppError> {
    list_page(&state, &actor, &drawer_id, CreateForm::default(), None).await
}

pub async fn create(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(drawer_id): Segments<String>,
    form: Result<Form<CreateForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let parent_id = chosen(&form.parent);
    match folders::create(&state.db, &actor, &drawer_id, parent_id, &form.name).await {
        Ok(_) => Ok(back_to_list(&drawer_id)),
        Err(Error::Invalid(error)) => {
            let page = list_page(&state, &actor, &drawer_id, form, Some(error)).await?;
            Ok((StatusCode::UNPROCESSABLE_ENTITY, page).into_response())
        }
        Err(error) => Err(error.into()),
    }
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
) -> Result<Response, AppError> {
    page(&state, &actor, &drawer_id, &id, None).await
}

pub async fn rename(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
    form: Result<Form<RenameForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let renamed = folders::rename(&state.db, &actor, &drawer_id, &id, &form.name).await;
    finish(&state, &actor, &drawer_id, &id, renamed).await
}

pub async fn move_to(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
    form: Result<Form<MoveForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let parent_id = chosen(&form.parent);
    let moved = folders::move_to(&state.db, &actor, &drawer_id, &id, parent_id).await;
    finish(&state, &actor, &drawer_id, &id, moved).await
}

pub async fn delete(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
) -> Result<Response, AppError> {
    let deleted = folders::delete(&state.db, &actor, &drawer_id, &id).await;
    finish(&state, &actor, &drawer_id, &id, deleted).await
}

/// Back to the list, or to the folder's page with the reason why nothing was changed.
async fn finish<T>(
    state: &AppState,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
    result: drawers::Result<T>,
) -> Result<Response, AppError> {
    match result {
        Ok(_) => Ok(back_to_list(drawer_id)),
        Err(Error::Invalid(error)) => {
            let page = page(state, actor, drawer_id, id, Some(error)).await?;
            Ok((StatusCode::UNPROCESSABLE_ENTITY, page).into_response())
        }
        Err(error) => Err(error.into()),
    }
}

fn back_to_list(drawer_id: &str) -> Response {
    Redirect::to(&format!("{}/folders", address(drawer_id))).into_response()
}

async fn list_page(
    state: &AppState,
    actor: &Actor,
    drawer_id: &str,
    form: CreateForm,
    error: Option<String>,
) -> Result<Response, AppError> {
    let (shell, drawer) = open(state, actor, drawer_id).await?;
    render(&FoldersPage {
        shell,
        drawer,
        folders: folder_rows(&state.db, actor, drawer_id).await?,
        counts: folders::item_counts(&state.db, actor, drawer_id).await?,
        form,
        error,
    })
}

async fn page(
    state: &AppState,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
    error: Option<String>,
) -> Result<Response, AppError> {
    let (shell, drawer) = open(state, actor, drawer_id).await?;
    let folders = folder_rows(&state.db, actor, drawer_id).await?;
    let folder = folders.iter().find(|folder| folder.id == id);
    let folder = folder.ok_or(AppError::NotFound)?;
    render(&FolderPage {
        shell,
        drawer_id: drawer.id,
        id: folder.id.clone(),
        path: folder.path.clone(),
        name: folder.name.clone(),
        parent_id: folder.parent_id.clone(),
        error,
        folders,
    })
}

async fn open(
    state: &AppState,
    actor: &Actor,
    drawer_id: &str,
) -> Result<(Shell, Drawer), AppError> {
    let drawer = service::read(&state.db, actor, drawer_id).await?;
    let drawer_address = address(&drawer.id);
    let mut shell = Shell::open(state, &actor.user, &drawer_address).await?;
    shell.custom_drawer = Some((drawer_address, drawer.name.clone()));
    Ok((shell, drawer))
}

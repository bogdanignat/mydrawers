use askama::Template;
use axum::{
    extract::{Form, State, rejection::FormRejection},
    response::{Redirect, Response},
};
use serde::Deserialize;
use sqlx::SqlitePool;

use super::{
    Segments, Shell, WebActor, address, due, folder_address, folder_rows,
    history::{History, history},
    item_address, render,
};
use crate::{
    AppState,
    drawers::{
        comments, files, item_move, items,
        model::{Actor, CommentPage, Drawer, DrawerFile, Item},
        service,
        values::{self, model::NewestValue},
    },
    error::AppError,
    markdown::{self, SafeHtml},
    pages::folder_tree::{FolderRow, chosen},
};

/// How many comments are on the page.
const NEWEST_COMMENTS: u32 = 50;

/// A comment that was refused, so that its text is not lost.
#[derive(Default)]
pub struct Draft {
    pub text: String,
    pub error: Option<String>,
}

#[derive(Template)]
#[template(path = "drawers/item.html")]
struct ItemPage<'a> {
    shell: Shell,
    drawer: Drawer,
    item: Item,
    /// The address and the name of what the item is in: its folder or the drawer.
    parent: (String, String),
    /// All those of the drawer.
    folders: Vec<FolderRow>,
    notes: SafeHtml,
    due: Option<String>,
    files: Vec<DrawerFile>,
    /// Files can be added.
    has_storage: bool,
    /// One for each series.
    values: &'a [NewestValue],
    /// Shown instead of `values` if they are from different times.
    history: Option<History<'a>>,
    comments: CommentPage,
    draft: Draft,
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
) -> Result<Response, AppError> {
    page(&state, &actor, &drawer_id, &id, Draft::default()).await
}

#[derive(Deserialize)]
pub struct MoveForm {
    folder: String,
}

pub async fn move_to(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
    form: Result<Form<MoveForm>, FormRejection>,
) -> Result<Redirect, AppError> {
    let Form(form) = form?;
    let folder_id = chosen(&form.folder);
    let item = item_move::move_one(&state.db, &actor, &drawer_id, &id, folder_id).await?;
    Ok(Redirect::to(&item_address(&item)))
}

pub async fn page(
    state: &AppState,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
    draft: Draft,
) -> Result<Response, AppError> {
    let db = &state.db;
    let (drawer, item) = find(db, actor, drawer_id, id).await?;
    let drawer_address = address(drawer_id);
    let mut shell = Shell::open(state, &actor.user, &drawer_address).await?;
    shell.custom_drawer = Some((drawer_address, drawer.name.clone()));
    // Typing in the search field must not replace a comment that is not sent yet.
    shell.live_search = false;
    let folders = folder_rows(db, actor, drawer_id).await?;
    let is_open = |folder: &&FolderRow| Some(&folder.id) == item.folder_id.as_ref();
    let parent = match folders.iter().find(is_open) {
        Some(folder) => (
            folder_address(drawer_id, Some(&folder.id)),
            folder.path.clone(),
        ),
        None => (address(drawer_id), drawer.name.clone()),
    };
    let newest = Some(NEWEST_COMMENTS);
    let values = values::latest::of_item(db, actor, drawer_id, &item.id).await?;
    render(&ItemPage {
        shell,
        parent,
        folders,
        notes: markdown::render_item_notes(item.content.notes.clone()).await?,
        due: due(&drawer.view_spec, &item),
        files: files::list_for_item(db, actor, &item.id).await?,
        has_storage: state.storage.is_some(),
        values: &values.newest,
        history: history(&values),
        comments: comments::list(db, actor, drawer_id, &item.id, None, newest).await?,
        draft,
        drawer,
        item,
    })
}

/// An item exists only at the address of its own drawer.
pub async fn find(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    id: &str,
) -> Result<(Drawer, Item), AppError> {
    let drawer = service::read(db, actor, drawer_id).await?;
    let item = items::read(db, actor, id).await?;
    match item.drawer_id == drawer.id {
        true => Ok((drawer, item)),
        false => Err(AppError::NotFound),
    }
}

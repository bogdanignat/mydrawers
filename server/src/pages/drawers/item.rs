use askama::Template;
use axum::{extract::State, response::Response};
use sqlx::SqlitePool;

use super::{Segments, Shell, WebActor, address, due, render};
use crate::{
    AppState,
    drawers::{
        comments, files, items,
        model::{Actor, CommentPage, Drawer, DrawerFile, Item},
        service,
        values::{self, model::NewestValue},
    },
    error::AppError,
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
struct ItemPage {
    shell: Shell,
    drawer: Drawer,
    item: Item,
    due: Option<String>,
    files: Vec<DrawerFile>,
    /// Files can be added.
    has_storage: bool,
    /// One for each series.
    values: Vec<NewestValue>,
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
    let newest = Some(NEWEST_COMMENTS);
    render(&ItemPage {
        shell,
        due: due(&drawer.view_spec, &item),
        files: files::list_for_item(db, actor, &item.id).await?,
        has_storage: state.storage.is_some(),
        values: values::latest::of_item(db, actor, drawer_id, &item.id).await?,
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

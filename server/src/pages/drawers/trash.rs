//! The trash of the user's own drawers. What deletes for good from it is in `delete`.

use askama::Template;
use axum::{
    extract::{Query, State, rejection::QueryRejection},
    response::{Redirect, Response},
};
use serde::Deserialize;

use super::{Segments, Shell, WebActor, address, item::find, render};
use crate::{
    AppState,
    drawers::{
        model::{TrashedDrawer, TrashedItem},
        trash,
    },
    error::AppError,
    notes::cursor::Cursor,
};

pub const PATH: &str = "/drawers/trash";
/// How many items are on a page.
const PAGE: u32 = 100;

#[derive(Template)]
#[template(path = "drawers/trash.html")]
struct TrashPage {
    shell: Shell,
    drawers: Vec<TrashedDrawer>,
    /// By the drawer they are in, each with at least one.
    items: Vec<Vec<TrashedItem>>,
    /// The first page, when this is another one.
    newest: Option<&'static str>,
    older: Option<String>,
}

#[derive(Deserialize)]
pub struct TrashQuery {
    cursor: Option<String>,
}

pub async fn list(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    query: Result<Query<TrashQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) = query?;
    let cursor = query.cursor.as_deref().map(str::parse::<Cursor>);
    let cursor = cursor.transpose()?;
    let trash = trash::list(&state.db, &actor, cursor.as_ref(), Some(PAGE)).await?;
    render(&TrashPage {
        shell: Shell::open(&state, &actor.user, PATH).await?,
        drawers: trash.drawers,
        items: by_drawer(trash.items),
        newest: cursor.map(|_| PATH),
        older: trash.next.map(|next| format!("{PATH}?cursor={next}")),
    })
}

/// In the order in which each drawer first appears.
fn by_drawer(items: Vec<TrashedItem>) -> Vec<Vec<TrashedItem>> {
    let mut groups: Vec<Vec<TrashedItem>> = Vec::new();
    for item in items {
        let mut known = groups.iter_mut();
        match known.find(|group| group[0].drawer_id == item.drawer_id) {
            Some(group) => group.push(item),
            None => groups.push(vec![item]),
        }
    }
    groups
}

pub async fn put_drawer(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Redirect, AppError> {
    trash::put_drawer(&state.db, &actor, &id).await?;
    Ok(Redirect::to("/"))
}

pub async fn put_item(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
) -> Result<Redirect, AppError> {
    find(&state.db, &actor, &drawer_id, &id).await?;
    trash::put_item(&state.db, &actor, &id).await?;
    Ok(Redirect::to(&address(&drawer_id)))
}

pub async fn restore_drawer(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Redirect, AppError> {
    trash::restore_drawer(&state.db, &actor, &id).await?;
    Ok(Redirect::to(&address(&id)))
}

pub async fn restore_item(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
) -> Result<Redirect, AppError> {
    trash::restore_item(&state.db, &actor, &drawer_id, &id).await?;
    Ok(Redirect::to(&format!("{}/items/{id}", address(&drawer_id))))
}

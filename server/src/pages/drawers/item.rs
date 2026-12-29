use askama::Template;
use axum::{extract::State, response::Response};
use sqlx::SqlitePool;

use super::{Segments, Shell, WebActor, address, due, render};
use crate::{
    AppState,
    drawers::{
        items,
        model::{Actor, Drawer, Item},
        service,
    },
    error::AppError,
};

#[derive(Template)]
#[template(path = "drawers/item.html")]
struct ItemPage {
    shell: Shell,
    drawer: Drawer,
    item: Item,
    due: Option<String>,
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
) -> Result<Response, AppError> {
    let (drawer, item) = find(&state.db, &actor, &drawer_id, &id).await?;
    let drawer_address = address(&drawer_id);
    let mut shell = Shell::open(&state, &actor.user, &drawer_address).await?;
    shell.custom_drawer = Some((drawer_address, drawer.name.clone()));
    render(&ItemPage {
        shell,
        due: due(&drawer.view_spec, &item),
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

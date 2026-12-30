//! Deleting is for good; a drawer or an item must already be in the trash. The services read the rights
//! of the user again before they write.

use axum::{extract::State, response::Redirect};

use super::{Segments, WebActor, address, trash::PATH};
use crate::{
    AppState,
    drawers::{files, trash},
    error::AppError,
};

pub async fn drawer(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Redirect, AppError> {
    trash::purge_drawer(&state.db, &actor, &id).await?;
    files::sweep_briefly(&state.db, state.storage.as_ref()).await;
    Ok(Redirect::to(PATH))
}

pub async fn item(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
) -> Result<Redirect, AppError> {
    trash::purge_item(&state.db, &actor, &drawer_id, &id).await?;
    files::sweep_briefly(&state.db, state.storage.as_ref()).await;
    Ok(Redirect::to(PATH))
}

pub async fn file(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, item_id, id)): Segments<(String, String, String)>,
) -> Result<Redirect, AppError> {
    let storage = state.storage.as_ref();
    files::delete(&state.db, storage, &actor, &drawer_id, &item_id, &id).await?;
    Ok(Redirect::to(&format!(
        "{}/items/{item_id}",
        address(&drawer_id)
    )))
}

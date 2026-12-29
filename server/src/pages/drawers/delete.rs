//! Deleting is for good. The services read the rights of the user again before they write.

use axum::{extract::State, response::Redirect};

use super::{Segments, WebActor, address, item::find};
use crate::{
    AppState,
    drawers::{files, items, service},
    error::AppError,
};

pub async fn drawer(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Redirect, AppError> {
    service::delete(&state.db, &actor, &id).await?;
    files::sweep_briefly(&state.db, state.storage.as_ref()).await;
    Ok(Redirect::to("/"))
}

pub async fn item(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
) -> Result<Redirect, AppError> {
    find(&state.db, &actor, &drawer_id, &id).await?;
    items::delete(&state.db, &actor, &id).await?;
    files::sweep_briefly(&state.db, state.storage.as_ref()).await;
    Ok(Redirect::to(&address(&drawer_id)))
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

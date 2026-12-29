//! Deleting is for good. The services read the rights of the user again before they write.

use axum::{extract::State, response::Redirect};

use super::{Segments, WebActor, address, item::find};
use crate::{
    AppState,
    drawers::{items, service},
    error::AppError,
};

pub async fn drawer(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Redirect, AppError> {
    service::delete(&state.db, &actor, &id).await?;
    Ok(Redirect::to("/"))
}

pub async fn item(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, id)): Segments<(String, String)>,
) -> Result<Redirect, AppError> {
    find(&state.db, &actor, &drawer_id, &id).await?;
    items::delete(&state.db, &actor, &id).await?;
    Ok(Redirect::to(&address(&drawer_id)))
}

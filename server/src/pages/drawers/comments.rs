//! Adding and deleting the comments of an item, which are shown on its page.

use axum::{
    Router,
    extract::{Form, State, rejection::FormRejection},
    http::StatusCode,
    middleware::{from_extractor_with_state, map_request_with_state},
    response::{IntoResponse, Redirect, Response},
    routing::post,
};
use serde::Deserialize;

use super::{
    Segments, WebActor, address,
    item::{self, Draft},
};
use crate::{
    AppState,
    auth::extract::CurrentUser,
    body,
    drawers::{Error, comments},
    error::AppError,
};

/// The longest comment has up to 48,000 bytes in a form. One that is several times too long still comes
/// back with the reason, instead of being lost.
const COMMENT_LIMIT: usize = 256 * 1024;

pub fn routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/drawers/{id}/items/{item}/comments", post(add))
        .route(
            "/drawers/{id}/items/{item}/comments/{comment}/delete",
            post(delete),
        )
        .route_layer(map_request_with_state(COMMENT_LIMIT, body::read))
        // Strangers must not make the server wait for so much. The handlers check the user again.
        .route_layer(from_extractor_with_state::<CurrentUser, _>(state))
}

#[derive(Deserialize)]
pub struct CommentForm {
    text: String,
}

async fn add(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, item_id)): Segments<(String, String)>,
    form: Result<Form<CommentForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(CommentForm { text }) = form?;
    let added = comments::add(&state.db, &actor, &drawer_id, &item_id, &text).await;
    let error = match added {
        Ok(_) => return Ok(back_to(&drawer_id, &item_id).into_response()),
        Err(Error::Invalid(error)) => Some(error),
        Err(error) => return Err(error.into()),
    };
    let draft = Draft { text, error };
    let page = item::page(&state, &actor, &drawer_id, &item_id, draft).await?;
    Ok((StatusCode::UNPROCESSABLE_ENTITY, page).into_response())
}

async fn delete(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, item_id, id)): Segments<(String, String, String)>,
) -> Result<Redirect, AppError> {
    comments::delete(&state.db, &actor, &drawer_id, &item_id, &id).await?;
    Ok(back_to(&drawer_id, &item_id))
}

fn back_to(drawer_id: &str, item_id: &str) -> Redirect {
    let drawer = address(drawer_id);
    Redirect::to(&format!("{drawer}/items/{item_id}#comments"))
}

//! Marking a task as done or not, from the page of its list.

use axum::{
    extract::{Form, State, rejection::FormRejection},
    http::HeaderMap,
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use url::form_urlencoded::Serializer;

use super::{PATH, Segments, WebActor, page};
use crate::{
    AppState,
    error::AppError,
    notes::cursor::Cursor,
    pages::htmx,
    tasks::{
        model::Actor,
        status::{self, Change},
    },
};

/// The page of the list on which the task was marked.
#[derive(Deserialize)]
pub struct Shown {
    cursor: Option<String>,
    mine: Option<String>,
}

pub async fn complete(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    headers: HeaderMap,
    form: Result<Form<Shown>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(shown) = form?;
    mark(&state, &actor, id, Change::Complete, &headers, shown).await
}

pub async fn reopen(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    headers: HeaderMap,
    form: Result<Form<Shown>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(shown) = form?;
    mark(&state, &actor, id, Change::Reopen, &headers, shown).await
}

async fn mark(
    state: &AppState,
    actor: &Actor,
    id: String,
    change: Change,
    headers: &HeaderMap,
    shown: Shown,
) -> Result<Response, AppError> {
    let cursor = shown.cursor.as_deref().map(str::parse::<Cursor>);
    let cursor = cursor.transpose()?;
    let changed = status::change(&state.db, actor, &[id], change).await?;
    let task = changed.first().ok_or(AppError::NotFound)?;
    // A redirect would make HTMX load the whole page again.
    if htmx::is_request(headers) {
        return page(state, actor, &task.list_id, cursor).await;
    }
    let query = Serializer::new(String::new())
        .extend_pairs(cursor.map(|cursor| ("cursor", cursor.to_string())))
        .extend_pairs(shown.mine.map(|_| ("mine", "1")))
        .finish();
    let list = format!("{PATH}/{}", task.list_id);
    let target = match query.as_str() {
        "" => list,
        _ => format!("{list}?{query}"),
    };
    Ok(Redirect::to(&target).into_response())
}

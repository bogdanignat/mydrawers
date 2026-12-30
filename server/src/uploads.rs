//! `PUT /uploads`: a file from an app, with a link from the tool `drawer_files_upload_link`. Only the
//! token in the header counts, never a cookie.

use std::{sync::Arc, time::Duration};

use axum::{
    Extension, Router,
    extract::{Request, State},
    http::{
        HeaderMap, StatusCode,
        header::{AUTHORIZATION, RETRY_AFTER, WWW_AUTHENTICATE},
    },
    middleware,
    response::{IntoResponse, Response},
    routing::put,
};
use tokio::sync::Semaphore;

use crate::{
    AppState,
    auth::bearer,
    body,
    drawers::{
        Error, FileError,
        files::{self, NewFile, Via, links},
    },
    error::{AppError, PlainError},
    security,
};

const BODY_TIMEOUT: Duration = Duration::from_secs(120);
/// Each file is in memory, at most 25 MB, until it is stored.
const MAX_AT_ONCE: usize = 4;
const RETRY_AFTER_SECS: &str = "10";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/uploads", put(add))
        .route_layer(Extension(Arc::new(Semaphore::new(MAX_AT_ONCE))))
        .route_layer(middleware::map_response(security::forbid_storing))
}

/// The body is read only after everything else was checked, and `files::upload` checks it again.
async fn add(
    State(state): State<AppState>,
    Extension(slots): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Response, PlainError> {
    let (parts, body) = request.into_parts();
    let link = match only_token(&parts.headers) {
        Some(token) => links::find(&state.db, token).await.map_err(explain)?,
        None => None,
    };
    let Some(link) = link else {
        return Ok(unauthorized());
    };
    // Between the two steps, so that a stranger takes no slot and a refusal does not use the link up.
    let Ok(_slot) = slots.try_acquire() else {
        return Ok(busy());
    };
    let Some(ticket) = link.redeem(&state.db).await.map_err(explain)? else {
        return Ok(unauthorized());
    };
    let storage = state.storage.as_ref();
    let storage = storage.ok_or(FileError::StorageUnavailable)?;

    let size = ticket.size_bytes;
    let content = body::bytes_within(size, BODY_TIMEOUT, body).await;
    let content = content.map_err(|status| match status {
        StatusCode::REQUEST_TIMEOUT => refused(status, "The file did not arrive in 2 minutes."),
        _ => wrong_size(status, size),
    })?;
    if content.len() != size {
        return Err(wrong_size(StatusCode::UNPROCESSABLE_ENTITY, size).into());
    }
    let (via, file) = (
        Via::App(&ticket.credential),
        NewFile::new(&ticket.name, content),
    );
    let (drawer_id, item_id) = (&ticket.drawer_id, &ticket.item_id);
    let added = files::upload(
        &state.db,
        storage,
        &ticket.actor,
        via,
        drawer_id,
        item_id,
        file,
    );
    added.await.map_err(explain)?;
    Ok((StatusCode::CREATED, "The file was added.").into_response())
}

/// `None` also if there are more: software in front of the server may have looked at another one.
fn only_token(headers: &HeaderMap) -> Option<&str> {
    match headers.get_all(AUTHORIZATION).iter().nth(1) {
        Some(_) => None,
        None => bearer::token(headers),
    }
}

/// The same for every token that is not accepted, whatever the reason.
fn unauthorized() -> Response {
    let body =
        "This upload link is not valid. A link works only once, for 10 minutes: ask for a new one.";
    let headers = [(WWW_AUTHENTICATE, "Bearer")];
    (StatusCode::UNAUTHORIZED, headers, body).into_response()
}

fn busy() -> Response {
    let body = "The server is receiving too many files right now. This upload link was not used: try it \
                again in a few seconds.";
    let headers = [(RETRY_AFTER, RETRY_AFTER_SECS)];
    (StatusCode::SERVICE_UNAVAILABLE, headers, body).into_response()
}

fn wrong_size(status: StatusCode, size: usize) -> AppError {
    let message = format!("The file must have exactly {size} bytes, as declared for this link.");
    refused(status, message)
}

fn refused(status: StatusCode, message: impl Into<String>) -> AppError {
    AppError::Refused(status, message.into())
}

/// The messages of the web app talk about pages.
fn explain(error: impl Into<FileError>) -> AppError {
    match error.into() {
        FileError::Other(error @ Error::NotFound(_)) => {
            refused(StatusCode::NOT_FOUND, error.to_string())
        }
        FileError::Other(Error::Forbidden) => refused(
            StatusCode::FORBIDDEN,
            "The app may no longer add files for this user.",
        ),
        error => error.into(),
    }
}

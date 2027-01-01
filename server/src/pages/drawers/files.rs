//! Adding files to a drawer and getting them back. The browser is never told to show one, except the
//! types of images and the PDFs that the server has recognized by their first bytes.

use std::time::Duration;

use axum::{
    body::Bytes,
    extract::{Multipart, Request, State, multipart::MultipartRejection},
    http::{
        HeaderMap, StatusCode,
        header::{CONTENT_DISPOSITION, CONTENT_TYPE, RETRY_AFTER},
    },
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use tokio::{sync::OwnedSemaphorePermit, time::timeout};

use super::{Segments, WebActor, address};
use crate::{
    AppState,
    auth::session,
    drawers::{
        FileError,
        files::{self, NewFile, Via},
        model::{Actor, DrawerFile},
    },
    error::AppError,
    pages::attachment,
    storage::Storage,
};

/// A page asks for all its pictures at once, so a download waits for its turn.
const SLOT_TIMEOUT: Duration = Duration::from_secs(30);

/// Keeps its slot for as long as the content is in memory, which is until the client has it. A slow
/// client can hold one for long: accepted, because the memory stays within its limit.
struct Held {
    content: Vec<u8>,
    _slot: OwnedSemaphorePermit,
}

impl AsRef<[u8]> for Held {
    fn as_ref(&self) -> &[u8] {
        &self.content
    }
}

/// For the whole request, whose files are in memory until the answer.
pub async fn take_upload_slot(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let Ok(_slot) = state.browser_slots.uploads.try_acquire() else {
        return busy();
    };
    next.run(request).await
}

pub async fn add(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((drawer_id, item_id)): Segments<(String, String)>,
    headers: HeaderMap,
    form: Result<Multipart, MultipartRejection>,
) -> Result<Redirect, AppError> {
    let storage = storage(&state)?;
    let Ok([file]) = <[NewFile; 1]>::try_from(chosen(form?).await?) else {
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        return Err(AppError::Refused(status, "Choose one file.".to_owned()));
    };
    let (db, via) = (
        &state.db,
        Via::Browser(session::token_from_cookie(&state.config, &headers)),
    );
    files::upload(db, storage, &actor, via, &drawer_id, &item_id, file).await?;
    let drawer = address(&drawer_id);
    Ok(Redirect::to(&format!("{drawer}/items/{item_id}")))
}

/// Each file becomes an item.
pub async fn add_items(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(drawer_id): Segments<String>,
    headers: HeaderMap,
    form: Result<Multipart, MultipartRejection>,
) -> Result<Redirect, AppError> {
    let storage = storage(&state)?;
    let files = chosen(form?).await?;
    let (db, session) = (
        &state.db,
        session::token_from_cookie(&state.config, &headers),
    );
    files::upload_to_new_items(db, storage, &actor, session, &drawer_id, files).await?;
    Ok(Redirect::to(&address(&drawer_id)))
}

pub async fn download(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let file = files::find(&state.db, &actor, &id).await?;
    let Some(content) = content(&state, &actor, &headers, &file).await? else {
        return Ok(busy());
    };
    let headers = [
        (CONTENT_TYPE, "application/octet-stream".to_owned()),
        (CONTENT_DISPOSITION, attachment(&file.name)),
    ];
    Ok((headers, content).into_response())
}

pub async fn image(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let file = files::find(&state.db, &actor, &id).await?;
    let image_type = file.image_type.ok_or(AppError::NotFound)?;
    let Some(content) = content(&state, &actor, &headers, &file).await? else {
        return Ok(busy());
    };
    let headers = [
        (CONTENT_TYPE, image_type.content_type()),
        (CONTENT_DISPOSITION, "inline"),
    ];
    Ok((headers, content).into_response())
}

pub async fn pdf(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let file = files::find(&state.db, &actor, &id).await?;
    let Some(content) = content(&state, &actor, &headers, &file).await? else {
        return Ok(busy());
    };
    if !content.starts_with(b"%PDF-") {
        return Err(AppError::NotFound);
    }
    let headers = [
        (CONTENT_TYPE, "application/pdf"),
        (CONTENT_DISPOSITION, "inline"),
    ];
    Ok((headers, content).into_response())
}

/// Only for showing the link: `pdf` decides by the content.
pub fn is_pdf_name(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".pdf")
}

/// `None` if no slot was free in time. That and the storage can take long, so the user must still be
/// signed in and see the file after them.
async fn content(
    state: &AppState,
    actor: &Actor,
    headers: &HeaderMap,
    file: &DrawerFile,
) -> Result<Option<Bytes>, AppError> {
    let slot = state.browser_slots.downloads.clone().acquire_owned();
    let Ok(Ok(slot)) = timeout(SLOT_TIMEOUT, slot).await else {
        return Ok(None);
    };
    let content = files::content(storage(state)?, file).await?;
    let session = session::token_from_cookie(&state.config, headers);
    // Also `false` for a disabled user.
    if !session::is_still(&mut *state.db.acquire().await?, session, &actor.user.id).await? {
        return Err(AppError::Forbidden);
    }
    files::find(&state.db, actor, &file.id).await?;
    let held = Held {
        content,
        _slot: slot,
    };
    Ok(Some(Bytes::from_owner(held)))
}

fn busy() -> Response {
    let message = "The server is busy with other files. Please try again in a few seconds.";
    let page = AppError::Refused(StatusCode::SERVICE_UNAVAILABLE, message.to_owned());
    ([(RETRY_AFTER, "10")], page).into_response()
}

/// A size as people read it.
pub fn size(bytes: &i64) -> String {
    const KB: i64 = 1024;
    const MB: i64 = KB * KB;
    match *bytes {
        ..KB => format!("{bytes} B"),
        KB..MB => format!("{} KB", bytes / KB),
        _ => format!("{:.1} MB", *bytes as f64 / MB as f64),
    }
}

fn storage(state: &AppState) -> Result<&Storage, FileError> {
    state.storage.as_ref().ok_or(FileError::StorageUnavailable)
}

/// A browser sends a file without a name when none was chosen.
async fn chosen(mut form: Multipart) -> Result<Vec<NewFile>, AppError> {
    let mut files = Vec::new();
    while let Some(field) = form.next_field().await? {
        let name = field.file_name().unwrap_or_default().to_owned();
        if field.name() == Some("file") && !name.is_empty() {
            files.push(NewFile::new(&name, field.bytes().await?));
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_have_a_unit() {
        let sizes = [0, 1023, 1024, 1024 * 1024 - 1, 1024 * 1024, 26_214_400];
        let sizes = sizes.map(|bytes| size(&bytes));
        assert_eq!(
            sizes,
            ["0 B", "1023 B", "1 KB", "1023 KB", "1.0 MB", "25.0 MB"]
        );
    }
}

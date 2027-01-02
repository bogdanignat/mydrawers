//! Adding files to a drawer and getting them back. The browser is never told to show one, except the
//! types of images and the PDFs that the server has recognized by their first bytes.

use axum::{
    body::Bytes,
    extract::{Multipart, Query, State, multipart::MultipartRejection, rejection::QueryRejection},
    http::{
        HeaderMap, StatusCode,
        header::{CONTENT_DISPOSITION, CONTENT_TYPE},
    },
    response::{IntoResponse, Redirect, Response},
};

use serde::Deserialize;

use super::{
    Segments, WebActor, address, folder_address,
    slots::{self, busy},
};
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

#[derive(Deserialize)]
pub struct AddQuery {
    folder: Option<String>,
}

/// Each file becomes an item, in the folder from the address.
pub async fn add_items(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(drawer_id): Segments<String>,
    query: Result<Query<AddQuery>, QueryRejection>,
    headers: HeaderMap,
    form: Result<Multipart, MultipartRejection>,
) -> Result<Redirect, AppError> {
    let storage = storage(&state)?;
    let Query(AddQuery { folder }) = query?;
    let folder = folder.as_deref();
    let files = chosen(form?).await?;
    let (db, session) = (
        &state.db,
        session::token_from_cookie(&state.config, &headers),
    );
    files::upload_to_new_items(db, storage, &actor, session, &drawer_id, folder, files).await?;
    Ok(Redirect::to(&folder_address(&drawer_id, folder)))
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
    let Some(slot) = slots::wait_for_download(state).await else {
        return Ok(None);
    };
    let content = files::content(storage(state)?, file).await?;
    let session = session::token_from_cookie(&state.config, headers);
    // Also `false` for a disabled user.
    if !session::is_still(&mut *state.db.acquire().await?, session, &actor.user.id).await? {
        return Err(AppError::Forbidden);
    }
    files::find(&state.db, actor, &file.id).await?;
    Ok(Some(slots::hold(content, slot)))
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

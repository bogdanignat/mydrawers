use axum::{
    extract::State,
    http::header::{CONTENT_DISPOSITION, CONTENT_TYPE},
    response::{IntoResponse, Response},
};

use super::{Segments, WebActor};
use crate::{AppState, error::AppError, notes::export, pages::attachment};

pub async fn download(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    let note = export::note(&state.db, &actor, &id).await?;
    let headers = [
        (CONTENT_TYPE, "text/markdown; charset=utf-8".to_owned()),
        (CONTENT_DISPOSITION, attachment(&note.file_name)),
    ];
    Ok((headers, note.content_md).into_response())
}

use axum::{
    extract::State,
    http::header::{CONTENT_DISPOSITION, CONTENT_TYPE},
    response::{IntoResponse, Response},
};

use super::{Segments, WebActor};
use crate::{AppState, error::AppError, notes::export};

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

pub async fn export(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
) -> Result<Response, AppError> {
    let archive = export::all(&state.db, &actor).await?;
    let headers = [
        (CONTENT_TYPE, "application/zip".to_owned()),
        (CONTENT_DISPOSITION, attachment("mydrawers.zip")),
    ];
    Ok((headers, archive).into_response())
}

/// The name twice: in plain ASCII, and exactly, encoded as in RFC 5987.
fn attachment(file_name: &str) -> String {
    let is_plain = |character: char| {
        character.is_ascii_alphanumeric() || matches!(character, ' ' | '-' | '.' | '_' | '(' | ')')
    };
    let plain = file_name.replace(|character| !is_plain(character), "_");
    let encoded = file_name.bytes().map(|byte| match byte {
        b'-' | b'.' | b'_' => char::from(byte).to_string(),
        _ if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
        _ => format!("%{byte:02X}"),
    });
    let encoded: String = encoded.collect();
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_names_stay_inside_the_header_value() {
        assert_eq!(
            attachment("a\"; x=\r\n%é.md"),
            "attachment; filename=\"a__ x_____.md\"; \
             filename*=UTF-8''a%22%3B%20x%3D%0D%0A%25%C3%A9.md"
        );
    }
}

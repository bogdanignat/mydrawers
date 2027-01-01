//! How many files of browsers are in memory at once.

use std::time::Duration;

use axum::{
    body::Bytes,
    extract::{Request, State},
    http::{StatusCode, header::RETRY_AFTER},
    middleware::Next,
    response::{IntoResponse, Response},
};
use tokio::{sync::OwnedSemaphorePermit, time::timeout};

use crate::{AppState, error::AppError};

/// A page asks for all its pictures at once, so a download waits for its turn.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);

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
pub async fn take_for_upload(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let Ok(_slot) = state.browser_slots.uploads.try_acquire() else {
        return busy();
    };
    next.run(request).await
}

/// `None` if no slot was free in time.
pub async fn wait_for_download(state: &AppState) -> Option<OwnedSemaphorePermit> {
    let slot = state.browser_slots.downloads.clone().acquire_owned();
    timeout(DOWNLOAD_TIMEOUT, slot).await.ok()?.ok()
}

pub fn hold(content: Vec<u8>, slot: OwnedSemaphorePermit) -> Bytes {
    Bytes::from_owner(Held {
        content,
        _slot: slot,
    })
}

pub fn busy() -> Response {
    let message = "The server is busy with other files. Please try again in a few seconds.";
    let page = AppError::Refused(StatusCode::SERVICE_UNAVAILABLE, message.to_owned());
    ([(RETRY_AFTER, "10")], page).into_response()
}

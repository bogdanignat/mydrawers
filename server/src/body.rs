use std::time::Duration;

use axum::{
    body::{Body, Bytes, to_bytes},
    extract::{Request, State},
    http::StatusCode,
};
use tokio::time::timeout;

use crate::error::AppError;

const TIMEOUT: Duration = Duration::from_secs(30);

/// Waits for the whole body, so that what runs next decides with it already here: a slow client
/// could otherwise send it long after its access was checked.
pub async fn read(State(limit): State<usize>, request: Request) -> Result<Request, AppError> {
    read_within(State((limit, TIMEOUT)), request).await
}

/// Like `read`, for bodies that need more time.
pub async fn read_within(
    State((limit, wait)): State<(usize, Duration)>,
    request: Request,
) -> Result<Request, AppError> {
    let (parts, body) = request.into_parts();
    let body = bytes_within(limit, wait, body).await;
    let body = body.map_err(AppError::BadRequest)?;
    Ok(Request::from_parts(parts, Body::from(body)))
}

/// The whole body, or the status with which to refuse it.
pub async fn bytes_within(limit: usize, wait: Duration, body: Body) -> Result<Bytes, StatusCode> {
    timeout(wait, to_bytes(body, limit))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        // Too large, or the client is gone and does not see the answer.
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)
}

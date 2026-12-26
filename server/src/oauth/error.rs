use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

/// What a client gets as JSON (RFC 6749, section 5.2): only a code, never the reason.
#[derive(Debug)]
pub enum OauthError {
    Refused(&'static str),
    Internal(anyhow::Error),
}

pub const INVALID_GRANT: OauthError = OauthError::Refused("invalid_grant");
pub const INVALID_REQUEST: OauthError = OauthError::Refused("invalid_request");

impl IntoResponse for OauthError {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Self::Refused(code) => (StatusCode::BAD_REQUEST, code),
            Self::Internal(error) => {
                tracing::error!("OAuth request failed: {error:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "server_error")
            }
        };
        (status, Json(json!({ "error": code }))).into_response()
    }
}

impl<E: Into<anyhow::Error>> From<E> for OauthError {
    fn from(error: E) -> Self {
        Self::Internal(error.into())
    }
}

//! Access with an `Authorization: Bearer` token. Cookies are never looked at here.

use axum::{
    extract::{Request, State},
    http::{
        HeaderMap, StatusCode,
        header::{AUTHORIZATION, WWW_AUTHENTICATE},
    },
    middleware::Next,
    response::{IntoResponse, Response},
};
use sqlx::SqlitePool;

use super::{mcp_token, scopes::Scopes};
use crate::{AppState, error::PlainError, repo::users::User};

/// Who is behind a token, and what the token allows.
#[derive(Debug, Clone)]
pub struct Identity {
    pub user: User,
    pub scopes: Scopes,
    /// The name the user gave to the token.
    pub label: String,
}

/// The only place that accepts tokens, whatever their kind. `None` if the token is not valid.
pub async fn identify(db: &SqlitePool, token: &str) -> sqlx::Result<Option<Identity>> {
    let accepted = mcp_token::authenticate(db, token).await?;
    Ok(accepted.map(|(user, scopes, label)| Identity {
        user,
        scopes,
        label,
    }))
}

/// Refuses requests without a valid token before their body is read. The body can come much later,
/// so whoever acts on it has to `identify` the token again.
pub async fn require(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, PlainError> {
    let Some(token) = token(request.headers()) else {
        return Ok(unauthorized("Bearer"));
    };
    if identify(&state.db, token).await?.is_none() {
        return Ok(unauthorized(r#"Bearer error="invalid_token""#));
    }
    Ok(next.run(request).await)
}

pub fn token(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = headers.get(AUTHORIZATION)?.to_str().ok()?.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(token.trim())
}

fn unauthorized(challenge: &'static str) -> Response {
    let headers = [(WWW_AUTHENTICATE, challenge)];
    let body = "A valid access token is required.";
    (StatusCode::UNAUTHORIZED, headers, body).into_response()
}

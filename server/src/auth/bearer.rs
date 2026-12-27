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

use super::{
    mcp_token,
    scopes::{Access, Scopes},
};
use crate::{AppState, config::Config, error::PlainError, oauth::access, repo::users::User};

/// Who is behind a token, and what the token allows.
#[derive(Debug, Clone)]
pub struct Identity {
    pub user: User,
    pub scopes: Scopes,
    /// The name the user gave to the token, or the name of the connected app.
    pub label: String,
    /// `None` for a personal token.
    pub app: Option<ConnectedApp>,
}

#[derive(Debug, Clone)]
pub struct ConnectedApp {
    /// New each time the user connects the app.
    pub grant_id: String,
    /// Always the same.
    pub client_id: String,
}

/// The only place that accepts tokens, whatever their kind. `None` if the token is not valid.
pub async fn identify(db: &SqlitePool, token: &str) -> sqlx::Result<Option<Identity>> {
    if token.starts_with(access::PREFIX) {
        return access::authenticate(db, token).await;
    }
    let accepted = mcp_token::authenticate(db, token).await?;
    Ok(accepted.map(|(user, scopes, label)| Identity {
        user,
        scopes,
        label,
        app: None,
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
        return Ok(unauthorized(&state.config, ""));
    };
    if identify(&state.db, token).await?.is_none() {
        return Ok(unauthorized(&state.config, r#"error="invalid_token", "#));
    }
    Ok(next.run(request).await)
}

pub fn token(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = headers.get(AUTHORIZATION)?.to_str().ok()?.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(token.trim())
}

/// Tells an MCP client where to start the OAuth flow, and what to ask for.
fn unauthorized(config: &Config, error: &str) -> Response {
    let challenge = format!(
        r#"Bearer {error}resource_metadata="{}/.well-known/oauth-protected-resource/mcp", scope="{}""#,
        config.public_url,
        Scopes::to(&config.modules, Access::Write),
    );
    let headers = [(WWW_AUTHENTICATE, challenge)];
    let body = "A valid access token is required.";
    (StatusCode::UNAUTHORIZED, headers, body).into_response()
}

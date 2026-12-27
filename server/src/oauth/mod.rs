//! The OAuth 2.1 authorization server for the app's own `/mcp`, so that a user can connect an MCP
//! client by signing in. All clients are public and none is trusted: only the user's approval on the
//! consent page gives access.

pub mod access;
mod authorize;
mod client;
mod consent;
mod document;
mod error;
mod exchange;
pub mod fetch;
pub mod grants;
mod metadata;
mod redirect_uri;
mod register;
mod token;

use axum::{
    Router,
    extract::{Request, State},
    middleware,
    routing::{get, post},
};

use self::error::{INVALID_REQUEST, OauthError};
use crate::{AppState, FORM_LIMIT, body, config::Config, security};

/// For the clients themselves, without the session cookie.
pub fn routes(config: &Config) -> Router<AppState> {
    let mut router = Router::new()
        .route("/oauth/token", post(token::exchange))
        .route("/oauth/revoke", post(token::revoke));
    if config.oauth_dcr {
        router = router.route("/oauth/register", post(register::register));
    }
    router
        .route_layer(middleware::map_request(read_form))
        .route_layer(middleware::map_response(security::forbid_storing))
        .route(
            "/.well-known/oauth-protected-resource",
            get(metadata::resource),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(metadata::resource),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(metadata::server),
        )
}

/// Anyone can send these, so a client that never finishes must not keep its connection.
async fn read_form(request: Request) -> Result<Request, OauthError> {
    let read = body::read(State(FORM_LIMIT), request).await;
    read.map_err(|_| INVALID_REQUEST)
}

/// The consent page, for the user's browser.
pub fn browser_routes() -> Router<AppState> {
    Router::new().route("/oauth/authorize", get(consent::show).post(consent::submit))
}

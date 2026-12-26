//! The OAuth 2.1 authorization server for the app's own `/mcp`, so that a user can connect an MCP
//! client by signing in. All clients are public and none is trusted: only the user's approval on the
//! consent page gives access.

pub mod access;
mod address;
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
    extract::DefaultBodyLimit,
    middleware,
    routing::{get, post},
};

use crate::{AppState, FORM_LIMIT, config::Config, security};

/// For the clients themselves, without the session cookie.
pub fn routes(config: &Config) -> Router<AppState> {
    let mut router = Router::new()
        .route("/oauth/token", post(token::exchange))
        .route("/oauth/revoke", post(token::revoke));
    if config.oauth_dcr {
        router = router.route("/oauth/register", post(register::register));
    }
    router
        .route_layer(DefaultBodyLimit::max(FORM_LIMIT))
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

/// The consent page, for the user's browser.
pub fn browser_routes() -> Router<AppState> {
    Router::new().route("/oauth/authorize", get(consent::show).post(consent::submit))
}

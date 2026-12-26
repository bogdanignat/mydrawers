pub mod admin;
mod assets;
pub mod auth;
mod body;
pub mod config;
pub mod db;
pub mod error;
pub mod healthcheck;
pub mod markdown;
pub mod mcp;
pub mod notes;
pub mod oauth;
mod pages;
pub mod repo;
pub mod secret;
mod security;
pub mod serve;

use std::sync::Arc;

use axum::{
    Extension, Router, middleware,
    routing::{get, post},
};
use sqlx::SqlitePool;

use auth::{csrf, google::provider::Provider};
use config::{Config, Module};
use error::AppError;
use oauth::fetch::Fetch;

const FORM_LIMIT: usize = 16 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    /// Reads the metadata documents of OAuth clients.
    pub fetch_document: Fetch,
}

pub fn app(state: AppState) -> Router {
    // Routes that do not use the session cookie are added here, outside the CSRF check.
    let mut router = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/static/{*path}", get(assets::serve));
    if state.config.modules.contains(&Module::Notes) {
        router = router
            .merge(mcp::http::routes(&state))
            .merge(oauth::routes(&state.config));
    }
    router
        .merge(browser_routes(state.clone()))
        .fallback(async || AppError::NotFound)
        // Last, so it also covers error responses and the 404 fallback.
        .layer(middleware::map_response(security::add_headers))
        .with_state(state)
}

/// Pages and forms, where the session cookie says who the user is.
fn browser_routes(state: AppState) -> Router<AppState> {
    let google = match Provider::new(&state.config) {
        Some(provider) => google_routes(provider),
        None => Router::new(),
    };
    let (notes, editor, oauth) = match state.config.modules.contains(&Module::Notes) {
        true => (
            pages::notes::routes().merge(connect_routes()),
            pages::notes::editor_routes(state.clone()),
            oauth::browser_routes(),
        ),
        false => (
            Router::new().route("/", get(pages::home)),
            Router::new(),
            Router::new(),
        ),
    };
    Router::new()
        .merge(google)
        .merge(notes)
        .route("/account", get(pages::account::show))
        .route("/account/name", post(pages::account::rename))
        .route("/account/password", post(pages::account::change_password))
        .route("/family", get(pages::family::show))
        .route("/family/invites", post(pages::family::invite))
        .route(
            "/family/invites/{id}/revoke",
            post(pages::family::revoke_invite),
        )
        .route("/family/members/{id}/role", post(pages::family::set_role))
        .route("/family/members/{id}/disable", post(pages::family::disable))
        .route("/family/members/{id}/enable", post(pages::family::enable))
        .merge(oauth)
        .route(
            "/invite/{token}",
            get(pages::invite::show).post(pages::invite::submit),
        )
        .route("/login", get(pages::login::show).post(pages::login::submit))
        .route("/logout", post(pages::login::logout))
        .route("/setup", get(pages::setup::show).post(pages::setup::submit))
        .route_layer(middleware::map_request_with_state(FORM_LIMIT, body::read))
        // After the layer above, because it reads longer forms with its own limit.
        .merge(editor)
        .route_layer(middleware::from_fn_with_state(state, csrf::protect))
        .route_layer(middleware::from_fn(pages::htmx::redirect_the_whole_page))
        .route_layer(middleware::map_response(security::forbid_storing))
}

/// Connected apps reach only the notes.
fn connect_routes() -> Router<AppState> {
    Router::new()
        .route("/connect", get(pages::connect::show))
        .route(
            "/connect/apps/{id}/disconnect",
            post(pages::connect::disconnect_app),
        )
        .route("/connect/tokens", post(pages::connect::create_token))
        .route(
            "/connect/tokens/{id}/revoke",
            post(pages::connect::revoke_token),
        )
}

fn google_routes(provider: Provider) -> Router<AppState> {
    Router::new()
        .route("/auth/google", get(pages::google::start))
        .route("/auth/google/callback", get(pages::google::callback))
        .route(
            "/account/google/unlink",
            post(pages::account::unlink_google),
        )
        .layer(Extension(Arc::new(provider)))
}

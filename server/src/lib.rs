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

const FORM_LIMIT: usize = 16 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: SqlitePool,
}

pub fn app(state: AppState) -> Router {
    // Routes that do not use the session cookie are added here, outside the CSRF check.
    let mut router = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/static/{*path}", get(assets::serve));
    if state.config.modules.contains(&Module::Notes) {
        router = router.merge(mcp::http::routes(&state));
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
    let (notes, editor) = match state.config.modules.contains(&Module::Notes) {
        true => (pages::notes::routes(), pages::notes::editor_routes()),
        false => (Router::new().route("/", get(pages::home)), Router::new()),
    };
    Router::new()
        .merge(google)
        .merge(notes)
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

fn google_routes(provider: Provider) -> Router<AppState> {
    Router::new()
        .route("/auth/google", get(pages::google::start))
        .route("/auth/google/callback", get(pages::google::callback))
        .layer(Extension(Arc::new(provider)))
}

mod assets;
pub mod config;
pub mod healthcheck;
mod pages;
mod security;
pub mod serve;

use std::sync::Arc;

use axum::{Router, middleware, routing::get};

use config::Config;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(pages::home))
        .route("/healthz", get(|| async { "ok" }))
        .route("/static/{*path}", get(assets::serve))
        // Last, so it also covers error responses and the 404 fallback.
        .layer(middleware::map_response(security::add_headers))
        .with_state(state)
}

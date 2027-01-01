pub mod actor;
pub mod admin;
mod assets;
pub mod auth;
mod backup;
mod body;
pub mod config;
pub mod db;
pub mod drawers;
pub mod error;
pub mod events;
pub mod healthcheck;
pub mod markdown;
pub mod mcp;
pub mod memory;
pub mod notes;
pub mod oauth;
pub mod outbound;
mod pages;
pub mod repo;
pub mod secret;
mod security;
pub mod serve;
pub mod storage;
pub mod tasks;
mod uploads;

use std::sync::Arc;

use axum::{
    Extension, Router, middleware,
    routing::{get, post},
};
use sqlx::SqlitePool;
use tokio::sync::Semaphore;

use auth::{csrf, google::provider::Provider};
use config::{Config, Module};
use drawers::files::BrowserSlots;
use error::AppError;
use oauth::fetch::Fetch;
use outbound::{download::Download, webhook::Post};
use storage::Storage;

const FORM_LIMIT: usize = 16 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    /// Reads the metadata documents of OAuth clients.
    pub fetch_document: Fetch,
    /// Sends the events of MCP.
    pub post_webhook: Post,
    /// Downloads the files attached in a chat.
    pub download_file: Download,
    /// From `files::slots_for_apps`.
    pub upload_slots: Arc<Semaphore>,
    /// From `files::slots_for_browsers`.
    pub browser_slots: BrowserSlots,
    /// The content of files, only if a storage is configured.
    pub storage: Option<Storage>,
}

pub fn app(state: AppState) -> Router {
    let uploads = match state.config.modules.contains(&Module::Drawers) {
        true => uploads::routes(),
        false => Router::new(),
    };
    // Routes that do not use the session cookie are added here, outside the CSRF check.
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/static/{*path}", get(assets::serve))
        .merge(mcp::http::routes(&state))
        .merge(uploads)
        .merge(oauth::routes(&state.config))
        .merge(browser_routes(state.clone()))
        .fallback(async || AppError::NotFound)
        // Last, so it also covers error responses and the 404 fallback.
        .layer(middleware::map_response_with_state(
            state.clone(),
            security::add_headers,
        ))
        .with_state(state)
}

/// Pages and forms, where the session cookie says who the user is.
fn browser_routes(state: AppState) -> Router<AppState> {
    let google = match Provider::new(&state.config) {
        Some(provider) => google_routes(provider),
        None => Router::new(),
    };
    let (notes, editor) = match state.config.modules.contains(&Module::Notes) {
        true => (
            pages::notes::routes(),
            pages::notes::editor_routes(state.clone()),
        ),
        false => (Router::new(), Router::new()),
    };
    let lists = match state.config.modules.contains(&Module::Tasks) {
        true => pages::lists::routes(),
        false => Router::new(),
    };
    let (drawers, comments, uploads) = match state.config.modules.contains(&Module::Drawers) {
        true => (
            pages::drawers::routes(),
            pages::drawers::comments::routes(state.clone()),
            pages::drawers::upload_routes(state.clone()),
        ),
        false => (Router::new(), Router::new(), Router::new()),
    };
    let modules = &state.config.modules;
    let search = match modules.contains(&Module::Notes) || modules.contains(&Module::Drawers) {
        true => Router::new().route("/search", get(pages::search::show)),
        false => Router::new(),
    };
    Router::new()
        .route("/", get(pages::dashboard))
        .merge(google)
        .merge(notes)
        .merge(lists)
        .merge(drawers)
        .merge(search)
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
        .merge(connect_routes())
        .merge(oauth::browser_routes())
        .route(
            "/invite/{token}",
            get(pages::invite::show).post(pages::invite::submit),
        )
        .route("/login", get(pages::login::show).post(pages::login::submit))
        .route("/logout", post(pages::login::logout))
        .route("/setup", get(pages::setup::show).post(pages::setup::submit))
        .route_layer(middleware::map_request_with_state(FORM_LIMIT, body::read))
        // After the layer above, because they read longer forms with their own limits.
        .merge(editor)
        .merge(comments)
        .merge(uploads)
        .route_layer(middleware::from_fn_with_state(state, csrf::protect))
        .route_layer(middleware::from_fn(pages::htmx::redirect_the_whole_page))
        .route_layer(middleware::map_response(security::forbid_storing))
}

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

//! Where users connect their AI apps.

pub mod snippets;

use askama::Template;
use axum::{
    extract::{Form, State, rejection::FormRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use url::Url;

use super::{
    Segments,
    access::{self, Field},
    render,
    shell::Shell,
};
use crate::{
    AppState,
    auth::{
        extract::CurrentUser,
        input, mcp_token,
        scopes::{Access, Scopes},
        session,
    },
    config::is_loopback,
    db::now,
    error::AppError,
    oauth::grants,
    repo::{mcp_tokens::TokenInfo, oauth_grants::GrantInfo, users::User},
    tasks::inbox,
};

const PATH: &str = "/connect";
const DAY: i64 = 24 * 60 * 60;
const LIFETIMES: &[(&str, &str)] = &[
    ("30", "30 days"),
    ("90", "90 days"),
    ("365", "365 days"),
    ("never", "Never"),
];

#[derive(Template)]
#[template(path = "settings/connect.html")]
struct ConnectPage<'a> {
    shell: Shell,
    endpoint: String,
    /// The address works only on the computer where the server runs.
    is_local: bool,
    /// Only some modules put something in the inbox.
    has_inbox: bool,
    apps: Vec<GrantInfo>,
    /// Without the revoked ones.
    tokens: Vec<TokenInfo>,
    form: &'a TokenForm,
    access: Vec<Field>,
    error: Option<&'a str>,
}

impl ConnectPage<'_> {
    fn has_expired(&self, token: &TokenInfo) -> bool {
        token.expires_at.is_some_and(|at| at <= now())
    }
}

#[derive(Template)]
#[template(path = "settings/token_created.html")]
struct TokenCreatedPage<'a> {
    shell: Shell,
    endpoint: String,
    name: &'a str,
    token: &'a str,
}

#[derive(Deserialize)]
pub struct TokenForm {
    name: String,
    #[serde(flatten)]
    access: Scopes,
    lifetime: String,
}

pub async fn show(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> Result<Response, AppError> {
    let form = TokenForm {
        name: String::new(),
        access: Scopes::to(&state.config.modules, Access::Read),
        lifetime: "90".to_owned(),
    };
    page(&state, &user, &form, None).await
}

/// The token is only in this response: the database has just its hash.
pub async fn create_token(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    headers: HeaderMap,
    form: Result<Form<TokenForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    // The page offers only valid choices.
    let unreadable = || AppError::BadRequest(StatusCode::UNPROCESSABLE_ENTITY);
    if !form.access.is_within(&offered(&state)) {
        return Err(unreadable());
    }
    let days = match form.lifetime.as_str() {
        "30" => Some(30),
        "90" => Some(90),
        "365" => Some(365),
        "never" => None,
        _ => return Err(unreadable()),
    };
    let name = input::name(&form.name).and_then(|name| match form.access.is_empty() {
        true => Err("Choose what the token gives access to."),
        false => Ok(name),
    });
    let name = match name {
        Ok(name) => name,
        Err(error) => {
            let page = page(&state, &user, &form, Some(error)).await?;
            return Ok((StatusCode::UNPROCESSABLE_ENTITY, page).into_response());
        }
    };
    // Loaded first: a failure after the token is created would lose it.
    let shell = Shell::open(&state, &user, PATH).await?;
    let expires_at = days.map(|days| now() + days * DAY);
    let session = session::token_from_cookie(&state.config, &headers);
    let created = mcp_token::create_in_session(
        &state.db,
        &user.id,
        session,
        &name,
        &form.access,
        expires_at,
    );
    let Some(token) = created.await? else {
        return Err(AppError::SignIn("/login".to_owned()));
    };
    render(&TokenCreatedPage {
        shell,
        endpoint: state.config.mcp_url(),
        name: &name,
        token: token.expose(),
    })
}

pub async fn revoke_token(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    match mcp_token::revoke(&state.db, &user.id, &id).await? {
        true => Ok(Redirect::to(PATH).into_response()),
        false => Err(AppError::NotFound),
    }
}

pub async fn disconnect_app(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    match grants::revoke_grant(&state.db, &user.id, &id).await? {
        true => Ok(Redirect::to(PATH).into_response()),
        false => Err(AppError::NotFound),
    }
}

fn offered(state: &AppState) -> Scopes {
    Scopes::to(&state.config.modules, Access::Write)
}

async fn page(
    state: &AppState,
    user: &User,
    form: &TokenForm,
    error: Option<&str>,
) -> Result<Response, AppError> {
    let mut tokens = mcp_token::list(&state.db, &user.id).await?;
    tokens.retain(|token| token.revoked_at.is_none());
    let public_url = Url::parse(&state.config.public_url);
    render(&ConnectPage {
        shell: Shell::open(state, user, PATH).await?,
        endpoint: state.config.mcp_url(),
        is_local: public_url.is_ok_and(|url| is_loopback(url.host())),
        has_inbox: inbox::is_used_by(&state.config.modules),
        apps: grants::list_grants(&state.db, &user.id).await?,
        tokens,
        form,
        access: access::fields(&offered(state), &form.access),
        error,
    })
}

pub mod access;
pub mod account;
pub mod connect;
pub mod family;
pub mod google;
pub mod htmx;
pub mod invite;
pub mod lists;
pub mod login;
pub mod notes;
pub mod setup;
mod shell;
mod time;

use askama::Template;
use axum::{
    extract::{FromRequestParts, Path, State},
    http::request::Parts,
    response::{Html, IntoResponse, Response},
};
use serde::de::DeserializeOwned;

use crate::{
    AppState,
    actor::{Actor, ActorKind},
    auth::extract::CurrentUser,
    error::AppError,
    repo::users::User,
};
use shell::Shell;

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    shell: Shell,
}

/// The first page when no module brings its own.
pub async fn home(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> Result<Response, AppError> {
    render(&Home {
        shell: Shell::open(&state, &user, "/").await?,
    })
}

/// The signed-in user, as the services know him.
pub struct WebActor(Actor);

impl FromRequestParts<AppState> for WebActor {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let CurrentUser(user) = CurrentUser::from_request_parts(parts, state).await?;
        Ok(Self(actor(user)))
    }
}

fn actor(user: User) -> Actor {
    Actor {
        kind: ActorKind::User,
        label: user.name.clone(),
        user,
    }
}

/// The variable parts of the path; an address that cannot be read does not exist.
pub struct Segments<T>(T);

impl<T: DeserializeOwned + Send> FromRequestParts<AppState> for Segments<T> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        match Path::from_request_parts(parts, state).await {
            Ok(Path(segments)) => Ok(Self(segments)),
            Err(_) => Err(AppError::NotFound),
        }
    }
}

pub(crate) fn render(template: &impl Template) -> Result<Response, AppError> {
    Ok(Html(template.render()?).into_response())
}

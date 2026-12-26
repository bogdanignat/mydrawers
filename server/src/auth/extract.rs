use axum::{
    extract::FromRequestParts,
    http::{Method, request::Parts},
};

use super::{next::login_url, session};
use crate::{
    AppState,
    error::AppError,
    repo::users::{self, Role, User},
};

/// The signed-in user; anonymous visitors are sent to sign in.
pub struct CurrentUser(pub User);

/// Like `CurrentUser`, but refuses everyone who is not an admin.
pub struct AdminUser(pub User);

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        if let Some(token) = session::token_from_cookie(&state.config, &parts.headers)
            && let Some(user) = session::find_user(&state.db, token).await?
        {
            return Ok(Self(user));
        }
        if !users::any_exists(&state.db).await? {
            return Err(AppError::SignIn("/setup".to_owned()));
        }
        // Only a GET can be repeated by following a link after signing in.
        let target = match (&parts.method, parts.uri.path_and_query()) {
            (&Method::GET, Some(target)) => target.as_str(),
            _ => "/",
        };
        Err(AppError::SignIn(login_url(target)))
    }
}

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let CurrentUser(user) = CurrentUser::from_request_parts(parts, state).await?;
        match user.role {
            Role::Admin => Ok(Self(user)),
            Role::Member => Err(AppError::Forbidden),
        }
    }
}

use askama::Template;
use axum::{
    extract::{Form, State, rejection::FormRejection},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use super::render;
use crate::{
    AppState,
    auth::{bootstrap::create_first_admin, input, password, session},
    error::AppError,
    repo::{setup_token, users},
    secret::{Secret, token_hash},
};

#[derive(Template, Default)]
#[template(path = "auth/setup.html")]
struct SetupPage<'a> {
    name: &'a str,
    email: &'a str,
    error: Option<&'a str>,
}

#[derive(Deserialize)]
pub struct SetupForm {
    token: Secret,
    name: String,
    email: String,
    password: Secret,
}

pub async fn show(State(state): State<AppState>) -> Result<Response, AppError> {
    if users::any_exists(&state.db).await? {
        return Err(AppError::NotFound);
    }
    render(&SetupPage::default())
}

pub async fn submit(
    State(state): State<AppState>,
    form: Result<Form<SetupForm>, FormRejection>,
) -> Result<Response, AppError> {
    if users::any_exists(&state.db).await? {
        return Err(AppError::NotFound);
    }
    let Form(form) = form?;
    let refuse = |status: StatusCode, error| {
        let page = render(&SetupPage {
            name: &form.name,
            email: &form.email,
            error: Some(error),
        })?;
        Ok((status, page).into_response())
    };

    // Before anything expensive: strangers do not have the token.
    let token = form.token.expose().trim();
    if !setup_token::matches(&state.db, token_hash(token)).await? {
        // A faster request may have used the token since the first check.
        if users::any_exists(&state.db).await? {
            return Err(AppError::NotFound);
        }
        return refuse(StatusCode::FORBIDDEN, "This setup token is not valid.");
    }
    let (email, name) = match validate(&form) {
        Ok(valid) => valid,
        Err(error) => return refuse(StatusCode::UNPROCESSABLE_ENTITY, error),
    };

    let hash = password::hash(form.password.expose()).await?;
    let user_id = create_first_admin(&state.db, Some(token), &email, &name, &hash)
        .await?
        // Another request with the same token was faster.
        .ok_or(AppError::NotFound)?;
    match session::create(&state.db, &user_id, Some(&hash)).await? {
        Some(token) => {
            let cookie = session::cookie(&state.config, &token);
            Ok((cookie, Redirect::to("/")).into_response())
        }
        None => Ok(Redirect::to("/login").into_response()),
    }
}

fn validate(form: &SetupForm) -> Result<(String, String), &'static str> {
    input::new_password(form.password.expose())?;
    Ok((input::email(&form.email)?, input::name(&form.name)?))
}

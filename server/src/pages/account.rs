use askama::Template;
use axum::{
    extract::{
        Form, Query, State,
        rejection::{FormRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode, header::RETRY_AFTER},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use super::{render, shell::Shell};
use crate::{
    AppState,
    auth::{
        account::{self, Outcome},
        client_ip::ClientIp,
        extract::CurrentUser,
        google::account::unlink,
        input, session,
    },
    error::AppError,
    repo::users::{self, SignInMethods, User},
    secret::Secret,
};

const PATH: &str = "/account";

#[derive(Template)]
#[template(path = "settings/account.html")]
struct AccountPage<'a> {
    shell: Shell,
    email: &'a str,
    methods: SignInMethods,
    google_enabled: bool,
    /// What was changed just now.
    notice: Option<&'a str>,
    error: Option<&'a str>,
}

#[derive(Deserialize)]
pub struct AccountQuery {
    #[serde(default)]
    changed: String,
}

#[derive(Deserialize)]
pub struct NameForm {
    name: String,
}

#[derive(Deserialize)]
pub struct PasswordForm {
    /// Missing for users without a password.
    current: Option<Secret>,
    new: Secret,
}

pub async fn show(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    query: Result<Query<AccountQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) = query?;
    let notice = match query.changed.as_str() {
        "name" => Some("Your name was changed."),
        "password" => Some(
            "Your password was changed. Your other devices were signed out and your AI apps were \
             disconnected, so connect them again.",
        ),
        _ => None,
    };
    page(&state, &user, notice, None).await
}

pub async fn rename(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    form: Result<Form<NameForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    match input::name(&form.name) {
        Ok(name) => {
            users::rename(&state.db, &user.id, &name).await?;
            Ok(Redirect::to("/account?changed=name").into_response())
        }
        Err(error) => refused(&state, &user, StatusCode::UNPROCESSABLE_ENTITY, error).await,
    }
}

pub async fn change_password(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    form: Result<Form<PasswordForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let session = session::token_from_cookie(&state.config, &headers).unwrap_or_default();
    let current = form.current.as_ref().map_or("", Secret::expose);
    match account::change_password(&state.db, &user, session, &ip, current, &form.new).await? {
        Outcome::Changed(token) => {
            let cookie = session::cookie(&state.config, &token);
            Ok((cookie, Redirect::to("/account?changed=password")).into_response())
        }
        Outcome::Rejected(error) => {
            refused(&state, &user, StatusCode::UNPROCESSABLE_ENTITY, error).await
        }
        Outcome::Limited { retry_after } => limited(&state, &user, retry_after).await,
    }
}

pub async fn unlink_google(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
) -> Result<Response, AppError> {
    if unlink(&state.db, &user.id).await? {
        return Ok(Redirect::to(PATH).into_response());
    }
    let error = "Set a password first: Google is your only way to sign in.";
    refused(&state, &user, StatusCode::CONFLICT, error).await
}

pub(super) async fn limited(
    state: &AppState,
    user: &User,
    retry_after: i64,
) -> Result<Response, AppError> {
    let error = "Too many attempts. Please try again later.";
    let page = refused(state, user, StatusCode::TOO_MANY_REQUESTS, error).await?;
    Ok(([(RETRY_AFTER, retry_after.to_string())], page).into_response())
}

pub(super) async fn refused(
    state: &AppState,
    user: &User,
    status: StatusCode,
    error: &str,
) -> Result<Response, AppError> {
    let page = page(state, user, None, Some(error)).await?;
    Ok((status, page).into_response())
}

async fn page(
    state: &AppState,
    user: &User,
    notice: Option<&str>,
    error: Option<&str>,
) -> Result<Response, AppError> {
    render(&AccountPage {
        shell: Shell::open(state, user, PATH).await?,
        email: &user.email,
        methods: users::sign_in_methods(&state.db, &user.id).await?,
        google_enabled: state.config.google.is_some(),
        notice,
        error,
    })
}

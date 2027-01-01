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

use super::render;
use crate::{
    AppState,
    auth::{
        client_ip::ClientIp,
        login::{Outcome, login},
        next::{google_url, safe_next},
        session,
    },
    config::Config,
    error::AppError,
    secret::Secret,
};

#[derive(Template)]
#[template(path = "auth/login.html")]
struct LoginPage<'a> {
    email: &'a str,
    next: &'a str,
    error: Option<&'a str>,
    google_url: Option<String>,
}

#[derive(Deserialize)]
pub struct LoginQuery {
    #[serde(default)]
    next: String,
}

#[derive(Deserialize)]
pub struct LoginForm {
    email: String,
    password: Secret,
    #[serde(default)]
    next: String,
}

pub async fn show(
    State(state): State<AppState>,
    query: Result<Query<LoginQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) = query?;
    let next = safe_next(&query.next).unwrap_or_default();
    page(&state.config, StatusCode::OK, "", next, None)
}

pub async fn submit(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    form: Result<Form<LoginForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let next = safe_next(&form.next).unwrap_or("/");
    let session = session::token_from_cookie(&state.config, &headers);
    match login(&state.db, &form.email, &form.password, &ip, session).await? {
        Outcome::SignedIn(token) => {
            let cookie = session::cookie(&state.config, &token);
            Ok((cookie, Redirect::to(next)).into_response())
        }
        Outcome::Refused => {
            let error = Some("Wrong email or password.");
            let status = StatusCode::UNAUTHORIZED;
            page(&state.config, status, &form.email, next, error)
        }
        Outcome::Limited { retry_after } => limited(&state.config, &form.email, next, retry_after),
    }
}

/// `next` must already be checked with `safe_next`.
pub(super) fn page(
    config: &Config,
    status: StatusCode,
    email: &str,
    next: &str,
    error: Option<&str>,
) -> Result<Response, AppError> {
    let page = render(&LoginPage {
        email,
        next,
        error,
        google_url: config.google.is_some().then(|| google_url(next)),
    })?;
    Ok((status, page).into_response())
}

pub(super) fn limited(
    config: &Config,
    email: &str,
    next: &str,
    retry_after: i64,
) -> Result<Response, AppError> {
    let error = Some("Too many attempts. Please try again later.");
    let page = page(config, StatusCode::TOO_MANY_REQUESTS, email, next, error)?;
    Ok(([(RETRY_AFTER, retry_after.to_string())], page).into_response())
}

pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if let Some(token) = session::token_from_cookie(&state.config, &headers) {
        session::delete(&state.db, token).await?;
    }
    let cookie = session::expired_cookie(&state.config);
    Ok((cookie, Redirect::to("/login")).into_response())
}

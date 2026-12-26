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
        next::safe_next,
        session,
    },
    error::AppError,
    secret::Secret,
};

#[derive(Template)]
#[template(path = "auth/login.html")]
struct LoginPage<'a> {
    email: &'a str,
    next: &'a str,
    error: Option<&'a str>,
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

pub async fn show(query: Result<Query<LoginQuery>, QueryRejection>) -> Result<Response, AppError> {
    let Query(query) = query?;
    render(&LoginPage {
        email: "",
        next: safe_next(&query.next).unwrap_or_default(),
        error: None,
    })
}

pub async fn submit(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    form: Result<Form<LoginForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let next = safe_next(&form.next);
    let page = |error| {
        render(&LoginPage {
            email: &form.email,
            next: next.unwrap_or_default(),
            error: Some(error),
        })
    };

    match login(&state.db, &form.email, &form.password, &ip).await? {
        Outcome::SignedIn(token) => {
            let cookie = session::cookie(&state.config, &token);
            Ok((cookie, Redirect::to(next.unwrap_or("/"))).into_response())
        }
        Outcome::Refused => {
            let page = page("Wrong email or password.")?;
            Ok((StatusCode::UNAUTHORIZED, page).into_response())
        }
        Outcome::Limited { retry_after } => {
            let page = page("Too many attempts. Please try again later.")?;
            let headers = [(RETRY_AFTER, retry_after.to_string())];
            Ok((StatusCode::TOO_MANY_REQUESTS, headers, page).into_response())
        }
    }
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

use askama::Template;
use axum::{
    extract::rejection::{FormRejection, QueryRejection},
    http::StatusCode,
    response::{Html, IntoResponse, Redirect, Response},
};

use crate::notes;

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorPage<'a> {
    heading: &'a str,
    message: &'a str,
}

/// The error of every handler, middleware and extractor. Clients never see internal details.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Carries the page where an anonymous visitor can sign in.
    #[error("not signed in")]
    SignIn(String),
    #[error("This request is not allowed.")]
    Forbidden,
    #[error("This page does not exist.")]
    NotFound,
    #[error("This request could not be read.")]
    BadRequest(StatusCode),
    /// The message says why, in words for the user.
    #[error("{1}")]
    Refused(StatusCode, String),
    #[error("The server had a problem. Please try again.")]
    Internal(#[from] anyhow::Error),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::SignIn(location) => return Redirect::to(location).into_response(),
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::BadRequest(status) | Self::Refused(status, _) => *status,
            Self::Internal(error) => {
                tracing::error!("request failed: {error:#}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        let page = ErrorPage {
            heading: match status {
                StatusCode::NOT_FOUND => "Not found",
                StatusCode::FORBIDDEN => "Not allowed",
                StatusCode::INTERNAL_SERVER_ERROR => "Something went wrong",
                _ => "This did not work",
            },
            message: &self.to_string(),
        };
        match page.render() {
            Ok(html) => (status, Html(html)).into_response(),
            Err(_) => (status, self.to_string()).into_response(),
        }
    }
}

impl From<notes::Error> for AppError {
    fn from(error: notes::Error) -> Self {
        use notes::Error::*;
        match error {
            NotFound => Self::NotFound,
            Forbidden => Self::Forbidden,
            Conflict { .. } => Self::Refused(StatusCode::CONFLICT, error.to_string()),
            TextNotFound | TextNotUnique | Invalid(_) => {
                Self::Refused(StatusCode::UNPROCESSABLE_ENTITY, error.to_string())
            }
            Internal(error) => Self::Internal(error),
        }
    }
}

impl From<sqlx::Error> for AppError {
    fn from(error: sqlx::Error) -> Self {
        Self::Internal(error.into())
    }
}

impl From<askama::Error> for AppError {
    fn from(error: askama::Error) -> Self {
        Self::Internal(error.into())
    }
}

impl From<FormRejection> for AppError {
    fn from(rejection: FormRejection) -> Self {
        Self::BadRequest(rejection.status())
    }
}

impl From<QueryRejection> for AppError {
    fn from(rejection: QueryRejection) -> Self {
        Self::BadRequest(rejection.status())
    }
}

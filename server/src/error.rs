use axum::{
    extract::rejection::{FormRejection, QueryRejection},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};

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
    #[error("Something went wrong. Please try again.")]
    Internal(#[from] anyhow::Error),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::SignIn(location) => return Redirect::to(location).into_response(),
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::BadRequest(status) => *status,
            Self::Internal(error) => {
                tracing::error!("request failed: {error:#}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        (status, self.to_string()).into_response()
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

use axum::{
    extract::{Request, State},
    http::{HeaderMap, Method, header::ORIGIN},
    middleware::Next,
    response::Response,
};

use crate::{AppState, error::AppError};

const SEC_FETCH_SITE: &str = "sec-fetch-site";

/// For routes that trust the session cookie: only the app's own pages may change anything.
pub async fn protect(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, AppError> {
    let read_only = matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    if !read_only && !is_same_origin(request.headers(), &state.config.public_url) {
        return Err(AppError::Forbidden);
    }
    Ok(next.run(request).await)
}

/// Every header that is present must agree, and at least one must be present.
pub fn is_same_origin(headers: &HeaderMap, public_url: &str) -> bool {
    let all_equal = |name: &str, expected: &str| {
        let mut values = headers.get_all(name).iter();
        values.all(|value| value == expected)
    };
    (headers.contains_key(SEC_FETCH_SITE) || headers.contains_key(ORIGIN))
        && all_equal(SEC_FETCH_SITE, "same-origin")
        && all_equal(ORIGIN.as_str(), public_url)
}

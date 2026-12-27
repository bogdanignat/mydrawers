use axum::{
    extract::State,
    http::{
        HeaderValue,
        header::{
            CACHE_CONTROL, CONTENT_SECURITY_POLICY, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY,
            X_CONTENT_TYPE_OPTIONS,
        },
    },
    response::Response,
};

use crate::AppState;

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    img-src 'self' data:; font-src 'self'; connect-src 'self'; form-action 'self'; \
    base-uri 'none'; frame-ancestors 'none'";

/// Put on a response by its handler: the origin, besides the app's own, to which the form on that
/// page may lead. Browsers apply `form-action` to the redirect after the form too.
#[derive(Clone)]
pub struct FormTarget(pub String);

/// The only place where security headers are set; `app` applies it to every response.
pub async fn add_headers(State(state): State<AppState>, mut response: Response) -> Response {
    let target = response.extensions().get::<FormTarget>();
    let csp = target.and_then(|FormTarget(origin)| {
        let form_action = format!("form-action 'self' {origin};");
        HeaderValue::try_from(CSP.replace("form-action 'self';", &form_action)).ok()
    });
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_SECURITY_POLICY,
        csp.unwrap_or(HeaderValue::from_static(CSP)),
    );
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    if state.config.is_https() {
        let year = HeaderValue::from_static("max-age=31536000");
        headers.insert(STRICT_TRANSPORT_SECURITY, year);
    }
    response
}

/// Keeps personal pages out of every cache, including the browser's after a logout.
pub async fn forbid_storing(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

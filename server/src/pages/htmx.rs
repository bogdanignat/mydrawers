use axum::{
    extract::Request,
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{LOCATION, VARY},
    },
    middleware::Next,
    response::Response,
};

pub fn is_request(headers: &HeaderMap) -> bool {
    headers.contains_key("hx-request")
}

/// The browser would follow a redirect on its own, and HTMX would put the page found there, such as
/// the login, inside the current one.
pub async fn redirect_the_whole_page(request: Request, next: Next) -> Response {
    let from_htmx = is_request(request.headers());
    let mut response = next.run(request).await;
    if from_htmx && let Some(location) = response.headers_mut().remove(LOCATION) {
        *response.status_mut() = StatusCode::NO_CONTENT;
        response.headers_mut().insert("hx-redirect", location);
    }
    let vary = HeaderValue::from_static("HX-Request");
    response.headers_mut().append(VARY, vary);
    response
}

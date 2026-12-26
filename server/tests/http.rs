mod common;

use axum::{
    http::{StatusCode, header},
    response::Response,
};
use common::TestApp;

async fn get(path: &str) -> Response {
    TestApp::without_users(&[]).await.get(path, "").await
}

#[tokio::test]
async fn static_refuses_missing_files_and_path_traversal() {
    for path in [
        "/static/missing.css",
        "/static/",
        "/static/../templates/home.html",
        "/static/..%2ftemplates%2fhome.html",
        "/static/%2e%2e/%2e%2e/server/Cargo.toml",
        "/static/%2fetc%2fpasswd",
    ] {
        assert_eq!(get(path).await.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn every_response_has_security_headers() {
    for path in ["/", "/healthz", "/static/htmx.min.js", "/static/no", "/no"] {
        let response = get(path).await;
        let headers = response.headers();
        assert_eq!(
            headers[header::CONTENT_SECURITY_POLICY],
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
             font-src 'self'; connect-src 'self'; form-action 'self'; base-uri 'none'; \
             frame-ancestors 'none'",
            "{path}"
        );
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::REFERRER_POLICY], "same-origin");
    }
}

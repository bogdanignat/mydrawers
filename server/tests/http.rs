mod common;

use axum::{
    http::{StatusCode, header},
    response::Response,
};
use common::{HTTPS, TestApp, text};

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
async fn pages_link_static_files_by_their_content() {
    let page = text(get("/setup").await).await;
    for name in ["app.css", "htmx.min.js", "app.js"] {
        let start = format!("\"/static/{name}?v=");
        let (_, rest) = page.split_once(&start).expect(name);
        let version = rest.split('"').next().unwrap();
        assert_eq!(version.len(), 16, "{name}");
        let file = get(&format!("/static/{name}?v={version}")).await;
        assert_eq!(file.status(), StatusCode::OK, "{name}");
        assert_eq!(file.headers()[header::CACHE_CONTROL], "no-cache");
        let etag = file.headers()[header::ETAG].to_str().unwrap();
        assert!(etag.starts_with(&format!("\"{version}")), "{name}: {etag}");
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

#[tokio::test]
async fn only_https_addresses_ask_browsers_to_stay_on_https() {
    let secure = TestApp::without_users(HTTPS).await;
    for path in ["/", "/healthz", "/static/no", "/no"] {
        let response = secure.get(path, "").await;
        let policy = &response.headers()[header::STRICT_TRANSPORT_SECURITY];
        assert_eq!(policy, "max-age=31536000", "{path}");
        let plain = get(path).await;
        let headers = plain.headers();
        assert!(!headers.contains_key(header::STRICT_TRANSPORT_SECURITY));
    }
}

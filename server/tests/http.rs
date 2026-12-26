mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use common::{TestApp, text};

async fn get(path: &str) -> Response {
    TestApp::without_users(&[]).await.get(path, "").await
}

async fn send(request: Request<Body>) -> Response {
    TestApp::without_users(&[]).await.send(request).await
}

#[tokio::test]
async fn healthz_answers_ok() {
    let response = get("/healthz").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(text(response).await, "ok");
}

#[tokio::test]
async fn home_page_links_the_embedded_assets() {
    let app = TestApp::new().await;
    let response = app.get("/", &app.session().await).await;
    assert_eq!(response.status(), StatusCode::OK);

    let html = text(response).await;
    assert!(html.contains("mydrawers</a>"));
    assert!(html.contains(r#"href="/static/app.css""#));
    assert!(html.contains(r#"src="/static/htmx.min.js""#));
    assert!(html.contains(r#"src="/static/app.js""#));
}

#[tokio::test]
async fn static_files_have_type_and_cache_headers() {
    for (path, content_type) in [
        ("/static/app.css", "text/css"),
        ("/static/htmx.min.js", "text/javascript"),
        ("/static/app.js", "text/javascript"),
    ] {
        let response = get(path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(response.headers()[header::CONTENT_TYPE], content_type);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");

        let request = Request::get(path)
            .header(header::IF_NONE_MATCH, &response.headers()[header::ETAG])
            .body(Body::empty())
            .unwrap();
        let revalidated = send(request).await;
        assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED, "{path}");
    }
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

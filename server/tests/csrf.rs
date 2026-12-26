mod common;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use common::TestApp;

const OWN: &str = "http://localhost:8080";

async fn logout_status(app: &TestApp, headers: &[(&str, &str)]) -> StatusCode {
    let mut request = Request::post("/logout");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    app.send(request.body(Body::empty()).unwrap())
        .await
        .status()
}

#[tokio::test]
async fn changes_are_accepted_only_from_the_own_origin() {
    let app = TestApp::new().await;
    for headers in [
        &[("sec-fetch-site", "same-origin")][..],
        &[("sec-fetch-site", "same-origin"), ("origin", OWN)],
        &[("origin", OWN)],
    ] {
        let status = logout_status(&app, headers).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{headers:?}");
    }
    for headers in [
        &[][..],
        &[("sec-fetch-site", "cross-site")],
        &[("sec-fetch-site", "same-site")],
        &[("sec-fetch-site", "none")],
        &[("sec-fetch-site", "cross-site"), ("origin", OWN)],
        &[("sec-fetch-site", "same-origin"), ("origin", "null")],
        &[
            ("sec-fetch-site", "same-origin"),
            ("origin", "https://evil.example"),
        ],
        &[("origin", "https://evil.example")],
        &[("origin", "http://localhost:8081")],
        &[("origin", "https://localhost:8080")],
        &[("origin", "http://localhost:8080.evil.example")],
        &[("origin", "null")],
        &[("origin", OWN), ("origin", "https://evil.example")],
        &[("referer", "http://localhost:8080/")],
    ] {
        let status = logout_status(&app, headers).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{headers:?}");
    }
}

#[tokio::test]
async fn login_and_setup_are_protected_and_reading_is_not() {
    let app = TestApp::new().await;
    let status = async |method: Method, path: &str| {
        let request = Request::builder().method(method).uri(path);
        let request = request.header("sec-fetch-site", "cross-site");
        app.send(request.body(Body::empty()).unwrap())
            .await
            .status()
    };
    for path in ["/login", "/setup", "/logout"] {
        for method in [Method::POST, Method::PUT, Method::DELETE] {
            assert_eq!(status(method, path).await, StatusCode::FORBIDDEN, "{path}");
        }
    }
    assert_eq!(status(Method::GET, "/login").await, StatusCode::OK);
    assert_eq!(status(Method::HEAD, "/login").await, StatusCode::OK);
}

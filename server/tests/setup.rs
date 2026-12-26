mod common;

use axum::http::{StatusCode, header};
use common::{EMAIL, PASSWORD, TestApp, config, form, location, text};
use mydrawers::{auth::bootstrap, repo::setup_token, secret::token_hash};

const TOKEN: &str = "setup-token-from-the-log";
const ADMIN: &[(&str, &str)] = &[
    ("MYDRAWERS_ADMIN_EMAIL", " Ana@Example.com "),
    ("MYDRAWERS_ADMIN_PASSWORD", PASSWORD),
];

async fn app_with_token() -> TestApp {
    let app = TestApp::without_users(&[]).await;
    let replaced = setup_token::replace(&app.state.db, token_hash(TOKEN)).await;
    replaced.unwrap();
    app
}

fn fields<'a>(token: &'a str, email: &'a str, password: &'a str) -> [(&'a str, &'a str); 4] {
    [
        ("token", token),
        ("name", "Ana"),
        ("email", email),
        ("password", password),
    ]
}

#[tokio::test]
async fn environment_creates_the_admin_only_once() {
    let app = TestApp::without_users(ADMIN).await;
    let db = &app.state.db;
    bootstrap::run(db, &app.state.config).await.unwrap();
    let signed_in = app.login(EMAIL, PASSWORD).await;
    assert_eq!(signed_in.status(), StatusCode::SEE_OTHER);
    assert_eq!(app.number("SELECT COUNT(*) FROM setup_tokens").await, 0);

    // With users, the variables are ignored, whatever they contain.
    for vars in [
        &[ADMIN[0], ("MYDRAWERS_ADMIN_PASSWORD", "another password")][..],
        &[ADMIN[0]],
    ] {
        bootstrap::run(db, &config(vars)).await.unwrap();
    }
    assert_eq!(app.number("SELECT COUNT(*) FROM users").await, 1);
    let signed_in = app.login(EMAIL, PASSWORD).await;
    assert_eq!(signed_in.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn incomplete_or_invalid_environment_stops_the_start() {
    for vars in [
        &[ADMIN[0]][..],
        &[ADMIN[1]],
        &[ADMIN[0], ("MYDRAWERS_ADMIN_PASSWORD", "too short")],
        &[("MYDRAWERS_ADMIN_EMAIL", "ana"), ADMIN[1]],
    ] {
        let app = TestApp::without_users(vars).await;
        let result = bootstrap::run(&app.state.db, &app.state.config).await;
        assert!(result.is_err(), "{vars:?}");
        assert_eq!(app.number("SELECT COUNT(*) FROM users").await, 0);
    }
}

#[tokio::test]
async fn every_start_replaces_the_setup_token() {
    let app = app_with_token().await;
    bootstrap::run(&app.state.db, &app.state.config)
        .await
        .unwrap();
    assert_eq!(app.number("SELECT COUNT(*) FROM setup_tokens").await, 1);
    let old = setup_token::matches(&app.state.db, token_hash(TOKEN)).await;
    assert!(!old.unwrap());
}

#[tokio::test]
async fn setup_page_creates_the_admin_and_then_disappears() {
    let app = app_with_token().await;
    assert_eq!(location(&app.get("/", "").await), "/setup");
    assert_eq!(app.get("/setup", "").await.status(), StatusCode::OK);

    let response = app.post("/setup", &fields(TOKEN, EMAIL, PASSWORD)).await;
    assert_eq!(location(&response), "/");
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert_eq!(app.get("/", cookie).await.status(), StatusCode::OK);

    assert_eq!(app.get("/setup", "").await.status(), StatusCode::NOT_FOUND);
    let again = app
        .post("/setup", &fields(TOKEN, "ion@example.com", PASSWORD))
        .await;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
    assert_eq!(app.number("SELECT COUNT(*) FROM setup_tokens").await, 0);
    let admins = "SELECT COUNT(*) FROM users WHERE role = 'admin'";
    assert_eq!(app.number(admins).await, 1);
}

#[tokio::test]
async fn wrong_token_and_invalid_fields_are_refused() {
    let app = app_with_token().await;
    for (token, email, password, status) in [
        ("wrong", EMAIL, PASSWORD, StatusCode::FORBIDDEN),
        ("", EMAIL, PASSWORD, StatusCode::FORBIDDEN),
        (TOKEN, "ana", PASSWORD, StatusCode::UNPROCESSABLE_ENTITY),
        (TOKEN, EMAIL, "too short", StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let response = app.post("/setup", &fields(token, email, password)).await;
        assert_eq!(response.status(), status, "{token} {email} {password}");
        let html = text(response).await;
        assert!(html.contains(r#"role="alert""#));
        assert!(html.contains(r#"name="name" type="text" autocomplete="name" value="Ana""#));
        assert!(!html.contains(TOKEN));
    }
    assert_eq!(app.number("SELECT COUNT(*) FROM users").await, 0);
}

#[tokio::test]
async fn parallel_setups_create_a_single_admin() {
    let app = app_with_token().await;
    let (first, second) = tokio::join!(
        app.send(form("/setup", &fields(TOKEN, EMAIL, PASSWORD))),
        app.send(form("/setup", &fields(TOKEN, "ion@example.com", PASSWORD))),
    );
    let mut statuses = [first.status(), second.status()];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::SEE_OTHER, StatusCode::NOT_FOUND]);
    assert_eq!(app.number("SELECT COUNT(*) FROM users").await, 1);
}

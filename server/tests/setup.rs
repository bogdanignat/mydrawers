mod common;

use std::time::Duration;

use axum::http::{StatusCode, header};
use common::{EMAIL, PASSWORD, TestApp, config, form, location, text};
use mydrawers::{
    auth::{bootstrap, input},
    db,
    repo::{
        setup_token,
        users::{self, Role},
    },
    secret::token_hash,
};
use tokio::time::sleep;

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
async fn start_during_the_creation_of_a_user_leaves_no_setup_token() {
    let app = TestApp::without_users(&[]).await;
    let mut tx = db::begin_write(&app.state.db).await.unwrap();
    let user = users::insert(&mut *tx, EMAIL, "Ana", Role::Admin, Some("hash"), None).await;
    user.unwrap();
    // The start sees no users yet, then waits for the write lock.
    let (started, ()) = tokio::join!(bootstrap::run(&app.state.db, &app.state.config), async {
        sleep(Duration::from_millis(200)).await;
        tx.commit().await.unwrap();
    });
    started.unwrap();
    assert_eq!(app.number("SELECT COUNT(*) FROM setup_tokens").await, 0);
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
    let too_long = "é".repeat(129);
    for (token, email, password, status) in [
        ("wrong", EMAIL, PASSWORD, StatusCode::FORBIDDEN),
        ("", EMAIL, PASSWORD, StatusCode::FORBIDDEN),
        (TOKEN, "ana", PASSWORD, StatusCode::UNPROCESSABLE_ENTITY),
        (TOKEN, EMAIL, "too short", StatusCode::UNPROCESSABLE_ENTITY),
        (TOKEN, EMAIL, &too_long, StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let response = app.post("/setup", &fields(token, email, password)).await;
        assert_eq!(response.status(), status, "{token} {email} {password}");
        let html = text(response).await;
        assert!(html.contains(r#"role="alert""#));
        assert!(html.contains(r#"name="name" type="text" autocomplete="name" value="Ana""#));
        assert!(!html.contains(TOKEN));
    }
    for name in ["", " ", "Ana\nMaria", &"a".repeat(101)] {
        let mut fields = fields(TOKEN, EMAIL, PASSWORD);
        fields[1].1 = name;
        let response = app.post("/setup", &fields).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(text(response).await.contains("Enter a name"), "{name:?}");
    }
    assert_eq!(app.number("SELECT COUNT(*) FROM users").await, 0);

    let longest = "é".repeat(128);
    let accepted = app.post("/setup", &fields(TOKEN, EMAIL, &longest)).await;
    assert_eq!(location(&accepted), "/");
}

#[test]
fn emails_are_those_that_the_login_form_accepts() {
    let longest_label = format!("ana@{}.com", "a".repeat(63));
    for email in [
        "ana@localhost",
        "ana@a-b.example.com",
        "o'neil+notes.1!#$%&*/=?^_`{|}~-@example.com",
        &longest_label,
    ] {
        assert_eq!(input::email(email).as_deref(), Ok(email));
    }
    assert_eq!(input::email(" Ana@Example.COM ").unwrap(), EMAIL);

    let long_label = format!("ana@{}.com", "a".repeat(64));
    let too_long = format!("{}@example.com", "a".repeat(243));
    for email in [
        "",
        "ana",
        "@example.com",
        "ana@",
        "ana@ion@example.com",
        "ana maria@example.com",
        "ana\n@example.com",
        "\"ana\"@example.com",
        "ană@example.com",
        "ana@exämple.com",
        "ana@exa_mple.com",
        "ana@.com",
        "ana@example.",
        "ana@example..com",
        "ana@-example.com",
        "ana@example-.com",
        "ana@[192.0.2.1]",
        &long_label,
        &too_long,
    ] {
        assert!(input::email(email).is_err(), "{email:?}");
    }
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

//! What can change between the check of a request and the user's approval.

use std::sync::Arc;

use axum::{
    http::{StatusCode, header},
    response::Response,
};
use serde_json::json;

use crate::{
    common::{TestApp, location, text},
    connection::{CALLBACK, Connection, parameter, serve},
};

const ID: &str = "https://app.example/client.json";

fn document() -> Vec<u8> {
    let document = json!({ "client_id": ID, "redirect_uris": [CALLBACK] });
    document.to_string().into()
}

async fn allow(connection: &Connection) -> Response {
    let path = connection.authorize(&[]);
    connection
        .decide(&path, &[("notes", "read"), ("decision", "allow")])
        .await
}

async fn assert_nothing_given(app: &TestApp) {
    for count in [
        "SELECT COUNT(*) FROM oauth_grants",
        "SELECT COUNT(*) FROM oauth_codes",
    ] {
        assert_eq!(app.number(count).await, 0, "{count}");
    }
}

async fn assert_client_refused(connection: &Connection) {
    let refused = allow(connection).await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    assert!(!refused.headers().contains_key(header::LOCATION));
    let page = text(refused).await;
    assert!(page.contains("no longer registered"), "{page}");
    assert_nothing_given(&connection.app).await;
}

#[tokio::test]
async fn session_that_ends_meanwhile_approves_nothing() {
    for end in [
        "DELETE FROM sessions",
        "UPDATE sessions SET expires_at = unixepoch()",
        "UPDATE users SET disabled_at = 1",
    ] {
        let mut app = TestApp::new().await;
        let db = app.state.db.clone();
        // The document is read after the session was checked.
        app.state.fetch_document = Arc::new(move |_| {
            let db = db.clone();
            Box::pin(async move {
                sqlx::query(end).execute(&db).await.unwrap();
                Ok(document())
            })
        });
        let connection = Connection::of(app, ID).await;
        let refused = allow(&connection).await;
        assert_eq!(refused.status(), StatusCode::SEE_OTHER, "{end}");
        assert_eq!(location(&refused), "/login", "{end}");
        assert_nothing_given(&connection.app).await;
    }
}

#[tokio::test]
async fn redirect_uri_that_is_removed_meanwhile_gets_no_code() {
    let mut app = TestApp::new().await;
    serve(&mut app).answer(Ok(document()));
    // Stands for another request, which saves a newer document right after this one's.
    app.execute(
        "CREATE TRIGGER newer_document AFTER INSERT ON oauth_clients BEGIN
             UPDATE oauth_clients SET redirect_uris = '[\"https://app.example/new\"]';
         END",
    )
    .await;
    assert_client_refused(&Connection::of(app, ID).await).await;
}

#[tokio::test]
async fn unused_registration_expires_without_any_cleanup() {
    let connection = Connection::new().await;
    let app = &connection.app;
    app.execute("UPDATE oauth_clients SET created_at = unixepoch() - 7 * 86400")
        .await;
    assert_client_refused(&connection).await;

    app.execute("UPDATE oauth_clients SET last_used_at = created_at")
        .await;
    assert!(parameter(&allow(&connection).await, "code").is_some());
}

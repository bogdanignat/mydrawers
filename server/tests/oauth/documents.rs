//! When the metadata document of a client is read, and what happens when that fails.

use axum::http::StatusCode;
use mydrawers::{
    auth::session,
    oauth::fetch::FetchError,
    repo::users::{self, Role},
};
use serde_json::json;

use crate::{
    common::{TestApp, text},
    connection::{CALLBACK, Connection, Documents, serve},
};

const ID: &str = "https://app.example/client.json";

fn document(client_id: &str, name: &str) -> Vec<u8> {
    let document = json!({
        "client_id": client_id, "client_name": name, "redirect_uris": [CALLBACK],
    });
    document.to_string().into()
}

async fn with_documents() -> (Connection, Documents) {
    let mut app = TestApp::new().await;
    let documents = serve(&mut app);
    (Connection::of(app, ID).await, documents)
}

#[tokio::test]
async fn errors_are_not_remembered() {
    let (connection, documents) = with_documents().await;
    for answer in [
        Err(FetchError::Unavailable),
        Err(FetchError::Refused),
        Ok(b"not JSON".to_vec()),
        Ok(document("https://app.example/other.json", "App")),
    ] {
        documents.answer(answer);
        let refused = connection.show(&[]).await;
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    }
    let clients = "SELECT COUNT(*) FROM oauth_clients";
    assert_eq!(connection.app.number(clients).await, 0);
    documents.answer(Ok(document(ID, "App")));
    let page = connection.show(&[]).await;
    assert_eq!(page.status(), StatusCode::OK);
    assert!(text(page).await.contains("app.example"));
    assert_eq!(documents.reads().len(), 5);
}

#[tokio::test]
async fn old_copy_replaces_only_a_document_that_cannot_be_read() {
    let (connection, documents) = with_documents().await;
    documents.answer(Ok(document(ID, "App")));
    connection.show(&[]).await;
    connection
        .app
        .execute("UPDATE oauth_clients SET fetched_at = unixepoch() - 6 * 86400")
        .await;
    for (answer, status) in [
        (Err(FetchError::Unavailable), StatusCode::OK),
        (Err(FetchError::Refused), StatusCode::BAD_REQUEST),
        (Ok(b"{}".to_vec()), StatusCode::BAD_REQUEST),
        (
            Ok(document("https://other.example/x", "App")),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        documents.answer(answer);
        assert_eq!(connection.show(&[]).await.status(), status);
    }

    connection
        .app
        .execute("UPDATE oauth_clients SET fetched_at = unixepoch() - 7 * 86400")
        .await;
    documents.answer(Err(FetchError::Unavailable));
    let refused = connection.show(&[]).await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn reads_are_limited_for_each_user() {
    let (mut connection, documents) = with_documents().await;
    // Not an address, so nothing is read or counted.
    connection.show(&[("client_id", "unknown")]).await;
    for _ in 0..20 {
        connection.show(&[]).await;
    }
    assert_eq!(documents.reads().len(), 20);
    documents.answer(Ok(document(ID, "App")));
    let limited = connection.show(&[]).await;
    assert_eq!(limited.status(), StatusCode::BAD_REQUEST);
    assert!(text(limited).await.contains("too many attempts"));
    assert_eq!(documents.reads().len(), 20);

    let db = &connection.app.state.db;
    let maria = users::insert(db, "maria@example.com", "Maria", Role::Member, None, None);
    let maria = session::create(db, &maria.await.unwrap(), None).await;
    connection.session = format!("mydrawers_session={}", maria.unwrap().unwrap().expose());
    assert_eq!(connection.show(&[]).await.status(), StatusCode::OK);
    assert_eq!(documents.reads().len(), 21);
}

#[tokio::test]
async fn saved_document_still_works_at_the_limit() {
    let (connection, documents) = with_documents().await;
    let app = &connection.app;
    documents.answer(Ok(document(ID, "App")));
    connection.show(&[]).await;
    let other = [("client_id", "https://other.example/client.json")];
    for _ in 0..19 {
        connection.show(&other).await;
    }
    assert_eq!(connection.show(&[]).await.status(), StatusCode::OK);
    app.execute("UPDATE oauth_clients SET fetched_at = unixepoch() - 6 * 86400")
        .await;
    assert_eq!(connection.show(&[]).await.status(), StatusCode::OK);
    app.execute("UPDATE oauth_clients SET fetched_at = unixepoch() - 7 * 86400")
        .await;
    let limited = connection.show(&[]).await;
    assert!(text(limited).await.contains("too many attempts"));
    assert_eq!(documents.reads().len(), 20);
}

#[tokio::test]
async fn tokens_never_need_the_document() {
    let (connection, documents) = with_documents().await;
    documents.answer(Ok(document(ID, "App")));
    let code = connection.code().await;
    documents.answer(Err(FetchError::Refused));
    connection
        .app
        .execute("UPDATE oauth_clients SET fetched_at = 0")
        .await;
    let (status, tokens) = connection.redeem(&code, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let refresh = tokens["refresh_token"].as_str().unwrap();
    assert_eq!(connection.refresh(refresh).await.0, StatusCode::OK);
    assert_eq!(documents.reads().len(), 1);
}

#[tokio::test]
async fn oldest_unused_document_makes_room_for_a_new_one() {
    let (connection, documents) = with_documents().await;
    let app = &connection.app;
    // The approved one is older than all others, and registered clients are not counted.
    app.execute(
        "WITH RECURSIVE n (i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 101)
         INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at, fetched_at,
                                    last_used_at)
         SELECT 'client-' || i, iif(i = 101, 'dcr', 'cimd'), 'App', '[]', unixepoch() - 2000 + i,
                iif(i = 101, NULL, unixepoch()), iif(i = 0, 1, NULL) FROM n",
    )
    .await;
    documents.answer(Ok(document(ID, "App")));
    assert_eq!(connection.show(&[]).await.status(), StatusCode::OK);
    let clients = "SELECT COUNT(*) FROM oauth_clients";
    assert_eq!(app.number(clients).await, 102);
    let oldest = "SELECT COUNT(*) FROM oauth_clients WHERE client_id = 'client-1'";
    assert_eq!(app.number(oldest).await, 0);
    let approved = "SELECT COUNT(*) FROM oauth_clients WHERE client_id = 'client-0'";
    assert_eq!(app.number(approved).await, 1);
}

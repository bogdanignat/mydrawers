//! When the metadata document of a client is read, and what happens when that fails.

use axum::http::StatusCode;
use mydrawers::oauth::fetch::FetchError;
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
async fn document_is_read_once_a_day() {
    let (connection, documents) = with_documents().await;
    documents.answer(Ok(document(ID, "Old name")));
    connection.show(&[]).await;
    documents.answer(Ok(document(ID, "New name")));
    let page = text(connection.show(&[]).await).await;
    assert!(page.contains("Old name"));
    connection
        .app
        .execute("UPDATE oauth_clients SET fetched_at = fetched_at - 86400")
        .await;
    let page = text(connection.show(&[]).await).await;
    assert!(page.contains("New name"));
    assert_eq!(documents.reads().len(), 2);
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

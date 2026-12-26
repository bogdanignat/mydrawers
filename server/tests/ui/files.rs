use axum::{
    body::to_bytes,
    http::{StatusCode, header},
};
use mydrawers::notes::model::Visibility;

use crate::{common::text, site::Site};

#[tokio::test]
async fn a_note_is_downloaded_as_a_markdown_file() {
    let site = Site::new().await;
    let title = "Cină; \"azi\"";
    let note = site
        .family
        .note(title, "# <b>Cină</b>", Visibility::Shared)
        .await;
    let path = format!("/notes/{}/download", note.info.id);
    let response = site.get(&path, &site.member).await;
    let headers = response.headers();
    assert_eq!(
        headers[header::CONTENT_TYPE],
        "text/markdown; charset=utf-8"
    );
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        headers[header::CONTENT_DISPOSITION],
        "attachment; filename=\"Cin__ -azi-.md\"; filename*=UTF-8''Cin%C4%83%3B%20-azi-.md"
    );
    assert_eq!(text(response).await, "# <b>Cină</b>");
}

#[tokio::test]
async fn all_notes_are_exported_as_a_zip() {
    let site = Site::new().await;
    site.shared().await;
    site.private().await;
    let response = site.get("/export", &site.member).await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers();
    assert_eq!(headers[header::CONTENT_TYPE], "application/zip");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(
        headers[header::CONTENT_DISPOSITION],
        "attachment; filename=\"mydrawers.zip\"; filename*=UTF-8''mydrawers.zip"
    );
    let archive = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert!(archive.starts_with(b"PK"));
    let contains = |name: &[u8]| archive.windows(name.len()).any(|part| part == name);
    assert!(contains(b"Shared/Recipe.md") && !contains(b"Diary"));
}

#[tokio::test]
async fn the_trash_is_restored_and_emptied() {
    let site = Site::new().await;
    let owner = &site.owner;
    let id = site.private().await.info.id;
    let put = format!("/notes/{id}/trash");
    let count = async || {
        let count = site.family.app.number("SELECT COUNT(*) FROM notes");
        count.await
    };

    assert_eq!(site.submit(&put, owner, &[]).await, "/");
    let page = site.page("/trash", owner).await;
    assert!(page.contains("<details class=\"group\">") && page.contains("cannot be brought back"));
    let restore = format!("/trash/{id}/restore");
    assert_eq!(
        site.submit(&restore, owner, &[]).await,
        format!("/notes/{id}")
    );

    // Only from the trash.
    let purge = format!("/trash/{id}/delete");
    let refused = site.post(&purge, owner, &[]).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(count().await, 1);

    site.submit(&put, owner, &[]).await;
    assert_eq!(site.submit(&purge, owner, &[]).await, "/trash");
    assert_eq!(count().await, 0);

    let id = site.shared().await.info.id;
    site.submit(&format!("/notes/{id}/trash"), owner, &[]).await;
    // An admin sees the note there, but empties only his own.
    site.submit("/trash/empty", &site.admin, &[]).await;
    assert_eq!(count().await, 1);
    site.submit("/trash/empty", owner, &[]).await;
    assert_eq!(count().await, 0);
}

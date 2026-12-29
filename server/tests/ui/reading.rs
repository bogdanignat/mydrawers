use axum::http::StatusCode;
use mydrawers::notes::service;

use crate::{common::text, site::Site};

#[tokio::test]
async fn sharing_leads_to_what_the_user_still_sees() {
    let site = Site::new().await;
    let id = site.private().await.info.id;
    let path = format!("/notes/{id}");
    let share = format!("{path}/share");
    let unshare = format!("{path}/unshare");
    assert_eq!(site.submit(&share, &site.owner, &[]).await, path);
    assert!(site.page(&path, &site.member).await.contains("Secret"));
    assert_eq!(site.submit(&unshare, &site.owner, &[]).await, path);
    site.submit(&share, &site.owner, &[]).await;
    assert_eq!(site.submit(&unshare, &site.admin, &[]).await, "/notes");
    let hidden = site.get(&path, &site.admin).await;
    assert_eq!(hidden.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_earlier_text_can_be_seen_and_restored() {
    let site = Site::new().await;
    let family = &site.family;
    let id = site.private().await.info.id;
    family.write(&family.owner, &id, "Changed").await.unwrap();
    let history = format!("/notes/{id}/history");
    let breadcrumb = "href=\"/notes\">Notes</a>";
    let page = site.page(&history, &site.owner).await;
    assert!(page.contains("Version 1: Diary") && page.contains(breadcrumb));
    let old = format!("{history}/1");
    let page = site.page(&old, &site.owner).await;
    assert!(page.contains(breadcrumb));
    assert!(
        page.contains("<p>Secret</p>") && page.contains("name=\"expected_version\" value=\"2\"")
    );

    let restore = format!("{old}/restore");
    let stale = site.post(&restore, &site.owner, &[("expected_version", "1")]);
    let stale = stale.await;
    assert_eq!(stale.status(), StatusCode::CONFLICT);
    assert!(text(stale).await.contains("changed in the meantime"));
    let note = service::read(family.db(), &family.owner, &id)
        .await
        .unwrap();
    assert_eq!(note.content_md, "Changed");

    let target = site.submit(&restore, &site.owner, &[("expected_version", "2")]);
    assert_eq!(target.await, format!("/notes/{id}"));
    let note = service::read(family.db(), &family.owner, &id)
        .await
        .unwrap();
    assert_eq!(note.content_md, "Secret");
}

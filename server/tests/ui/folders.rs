use axum::http::StatusCode;
use mydrawers::notes::folders;

use crate::{common::text, site::Site};

async fn id(site: &Site, name: &str) -> String {
    let all = folders::list(site.family.db(), &site.family.owner)
        .await
        .unwrap();
    let folder = all.into_iter().find(|folder| folder.name == name);
    folder.unwrap().id
}

#[tokio::test]
async fn folders_are_created_renamed_moved_and_deleted() {
    let site = Site::new().await;
    let owner = &site.owner;
    site.submit("/folders", owner, &[("name", "Work"), ("parent", "")])
        .await;
    let work = id(&site, "Work").await;
    site.submit("/folders", owner, &[("name", "Old"), ("parent", &work)])
        .await;
    let old = id(&site, "Old").await;

    let path = format!("/folders/{old}");
    site.submit(&format!("{path}/rename"), owner, &[("name", "New")])
        .await;
    assert!(site.page(&path, owner).await.contains("Work / New"));
    site.submit(&format!("{path}/move"), owner, &[("parent", "")])
        .await;
    assert!(!site.page(&path, owner).await.contains("Work / New"));
    site.submit(&format!("{path}/delete"), owner, &[]).await;
    assert_eq!(site.get(&path, owner).await.status(), StatusCode::NOT_FOUND);
}

/// The title and the texts of a page, without tags and their attributes.
fn visible(page: &str) -> String {
    let texts = page.split('<').filter_map(|part| part.split_once('>'));
    texts.map(|(_, text)| text).collect::<Vec<_>>().join("\n")
}

#[tokio::test]
async fn folders_are_called_drawers_on_the_pages() {
    let site = Site::new().await;
    let owner = &site.owner;
    site.submit("/folders", owner, &[("name", "Work"), ("parent", "")])
        .await;
    let work = id(&site, "Work").await;
    site.submit("/folders", owner, &[("name", "Old"), ("parent", &work)])
        .await;
    let note = site.private().await.info.id;

    for (path, expected) in [
        ("/notes".to_owned(), "Manage drawers"),
        (format!("/notes?folder={work}"), "Edit drawer"),
        ("/notes/new".to_owned(), "No drawer"),
        (format!("/notes/{note}"), "Move to a drawer"),
        ("/folders".to_owned(), "New drawer"),
        (format!("/folders/{work}"), "Delete drawer"),
    ] {
        let page = visible(&site.page(&path, owner).await);
        assert!(page.contains(expected), "{path}: {page}");
        assert!(!page.to_lowercase().contains("folder"), "{path}: {page}");
    }

    let path = format!("/folders/{work}");
    for (path, fields, expected) in [
        (
            "/folders".to_owned(),
            vec![("name", "Work"), ("parent", "")],
            "There is already a drawer",
        ),
        (
            format!("{path}/rename"),
            vec![("name", "")],
            "The drawer name must",
        ),
        (
            format!("{path}/move"),
            vec![("parent", work.as_str())],
            "A drawer cannot be moved into itself.",
        ),
    ] {
        let refused = site.post(&path, owner, &fields).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let page = visible(&text(refused).await);
        assert!(page.contains(expected), "{path}: {page}");
        assert!(!page.to_lowercase().contains("folder"), "{path}: {page}");
    }
}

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
    let page = site.page("/folders", owner).await;
    assert!(page.contains("Edit Work / Old") && page.contains("depth-1"));

    let path = format!("/folders/{old}");
    let page = site.page(&path, owner).await;
    // It cannot be moved into itself.
    assert!(page.contains(&format!("<option value=\"{work}\" selected>")));
    assert!(!page.contains(&format!("<option value=\"{old}\"")));
    site.submit(&format!("{path}/rename"), owner, &[("name", "New")])
        .await;
    assert!(site.page(&path, owner).await.contains("Work / New"));
    site.submit(&format!("{path}/move"), owner, &[("parent", "")])
        .await;
    assert!(!site.page(&path, owner).await.contains("Work / New"));
    site.submit(&format!("{path}/delete"), owner, &[]).await;
    assert_eq!(site.get(&path, owner).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn refused_changes_say_why() {
    let site = Site::new().await;
    let owner = &site.owner;
    site.submit("/folders", owner, &[("name", "Work"), ("parent", "")])
        .await;
    let work = id(&site, "Work").await;
    site.submit("/folders", owner, &[("name", "Old"), ("parent", &work)])
        .await;
    let old = id(&site, "Old").await;

    let refused = async |path: String, fields: &[(&str, &str)], reason: &str| {
        let response = site.post(&path, owner, fields).await;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{path}"
        );
        let page = text(response).await;
        assert!(
            page.contains("role=\"alert\"") && page.contains(reason),
            "{path}"
        );
        page
    };
    let taken = "already a folder with this name";
    let new = [("name", "work"), ("parent", "")];
    let page = refused("/folders".to_owned(), &new, taken).await;
    assert!(page.contains("name=\"name\" type=\"text\" autocomplete=\"off\" value=\"work\""));
    let path = format!("/folders/{work}");
    refused(format!("{path}/rename"), &[("name", "")], "folder name").await;
    let page = refused(format!("{path}/move"), &[("parent", &old)], "into itself").await;
    // Nor is it offered.
    assert!(!page.contains(&format!("<option value=\"{old}\"")));
    refused(format!("{path}/delete"), &[], "Only an empty folder").await;
}

use axum::http::StatusCode;
use mydrawers::notes::folders;

use crate::site::Site;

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

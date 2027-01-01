use axum::http::StatusCode;
use mydrawers::notes::{
    cursor::Cursor,
    folders,
    model::{NewNote, Visibility},
    service,
};

use crate::{
    common::{family::new_note, text},
    site::Site,
};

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

/// The texts of the main content of a page, without tags and their attributes.
fn visible(page: &str) -> String {
    let (_, main) = page.split_once("<main").unwrap();
    let (main, _) = main.split_once("</main>").unwrap();
    let texts = main.split('<').filter_map(|part| part.split_once('>'));
    texts.map(|(_, text)| text).collect::<Vec<_>>().join("\n")
}

#[tokio::test]
async fn folders_are_cards_with_the_number_of_their_notes() {
    const GRID: &str = "aria-label=\"Folders\"";
    let site = Site::new().await;
    let (owner, db) = (&site.owner, site.family.db());
    for path in ["/notes", "/folders"] {
        assert!(!site.page(path, owner).await.contains(GRID), "{path}");
    }

    let actor = &site.family.owner;
    let work = folders::create(db, actor, None, "Work").await.unwrap().id;
    let old = folders::create(db, actor, Some(&work), "Old").await;
    let old = old.unwrap().id;
    let note = NewNote {
        folder_id: Some(work.clone()),
        tags: vec!["soup".to_owned()],
        ..new_note("Recipe", "Soup", Visibility::Shared)
    };
    let note = service::create(db, actor, note).await.unwrap().info;
    let (to_work, to_old) = (
        format!("href=\"/notes?folder={work}\""),
        format!("href=\"/notes?folder={old}\""),
    );

    let page = site.page("/notes", owner).await;
    assert!(page.contains(GRID) && page.contains(&to_work));
    assert!(page.contains(">1 folder · 1 note<"));
    assert!(!page.contains(&to_old));
    let page = site.page(&format!("/notes?folder={work}"), owner).await;
    assert!(page.contains(GRID) && page.contains(&to_old) && page.contains(">0 notes<"));
    assert!(page.contains("Up to</span> <span class=\"truncate\">All notes<"));
    let page = site.page(&format!("/notes?folder={old}"), owner).await;
    assert!(!page.contains(GRID) && page.contains(&to_work));
    assert!(page.contains("Up to</span> <span class=\"truncate\">Work<"));

    let page = site.page("/folders", owner).await;
    assert!(page.contains(&format!("href=\"/folders/{work}\"")));
    assert!(page.contains(&format!("href=\"/folders/{old}\"")) && page.contains(">Work / <"));

    let next = Cursor {
        updated_at: note.updated_at + 1,
        id: note.id,
    };
    for filter in [
        "tag=soup".to_owned(),
        "shared=1".to_owned(),
        format!("cursor={next}"),
        format!("folder={work}&cursor={next}"),
    ] {
        let page = site.page(&format!("/notes?{filter}"), owner).await;
        assert!(page.contains("Recipe") && !page.contains(GRID), "{filter}");
    }
    // The note is shared, its folder is not.
    for cookie in [&site.member, &site.admin] {
        let page = site.page("/notes", cookie).await;
        assert!(page.contains("Recipe") && !page.contains(GRID));
        assert!(!site.page("/folders", cookie).await.contains(GRID));
    }
}

#[tokio::test]
async fn folders_are_called_folders_on_the_pages() {
    let site = Site::new().await;
    let owner = &site.owner;
    site.submit("/folders", owner, &[("name", "Work"), ("parent", "")])
        .await;
    let work = id(&site, "Work").await;
    site.submit("/folders", owner, &[("name", "Old"), ("parent", &work)])
        .await;
    let note = site.private().await.info.id;

    for (path, expected) in [
        ("/notes".to_owned(), "Manage folders"),
        (format!("/notes?folder={work}"), "Edit folder"),
        ("/notes/new".to_owned(), "No folder"),
        (format!("/notes/{note}"), "Move to a folder"),
        ("/folders".to_owned(), "New folder"),
        (format!("/folders/{work}"), "Delete folder"),
    ] {
        let page = visible(&site.page(&path, owner).await);
        assert!(page.contains(expected), "{path}: {page}");
        assert!(!page.to_lowercase().contains("drawer"), "{path}: {page}");
    }

    let path = format!("/folders/{work}");
    for (path, fields) in [
        (
            "/folders".to_owned(),
            &[("name", "Work"), ("parent", "")][..],
        ),
        (format!("{path}/rename"), &[("name", "")]),
        (format!("{path}/move"), &[("parent", &work)]),
    ] {
        let refused = site.post(&path, owner, fields).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let page = visible(&text(refused).await);
        assert!(!page.to_lowercase().contains("drawer"), "{path}: {page}");
    }
}

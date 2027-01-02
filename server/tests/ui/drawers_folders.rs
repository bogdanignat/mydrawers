use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use mydrawers::{
    drawers::{
        folders, items,
        model::{
            Drawer, Item,
            Visibility::{self, Private, Shared},
        },
    },
    storage::Storage,
};

use crate::{
    common::{
        drawers::{add, new_drawer, share_with, stored, titled},
        location,
    },
    drawers::{UNKNOWN, spec},
    markup::{HOSTILE, assert_clean},
    site::Site,
};

async fn drawer(site: &Site, visibility: Visibility) -> Drawer {
    let owner = &site.family.owner;
    new_drawer(&site.family, owner, visibility, spec("list", "slate")).await
}

async fn folder(site: &Site, drawer: &Drawer, parent_id: Option<&str>, name: &str) -> String {
    let (db, owner) = (site.family.db(), &site.family.owner);
    let created = folders::create(db, owner, &drawer.id, parent_id, name).await;
    created.unwrap().id
}

/// A folder in another drawer that everyone sees.
async fn foreign_folder(site: &Site) -> String {
    let other = drawer(site, Shared).await;
    folder(site, &other, None, "Foreign").await
}

async fn item_in(site: &Site, drawer: &Drawer, folder_id: &str, title: &str) -> Item {
    let (db, owner) = (site.family.db(), &site.family.owner);
    let new = vec![(titled(title), Some(folder_id.to_owned()))];
    let created = items::create_with_folders(db, owner, &drawer.id, new).await;
    created.unwrap().remove(0)
}

#[tokio::test]
async fn a_drawer_is_browsed_by_its_folders() {
    let site = Site::new().await;
    let drawer = drawer(&site, Shared).await;
    let page = format!("/drawers/{}", drawer.id);
    let at = |folder: &str| format!("{page}?folder={folder}");
    let novels = folder(&site, &drawer, None, "Novels").await;
    let old = folder(&site, &drawer, Some(&novels), "Old").await;
    add(
        &site.family,
        &site.family.owner,
        &drawer.id,
        titled("Loose"),
    )
    .await;
    let hamlet = item_in(&site, &drawer, &novels, "Hamlet").await;
    item_in(&site, &drawer, &old, "Emma").await;

    let to = |folder: &str| format!("href=\"{}\"", at(folder));
    let trash = format!("action=\"{page}/trash\"");
    let confirm = ">Move drawer to trash<";
    let parts = [">Loose<", ">Hamlet<", ">Emma<", &to(&old), &trash, confirm];
    for (path, expected) in [
        (page.clone(), [true, false, false, false, true, true]),
        // In a folder, it would seem to move only the folder to the trash.
        (at(&novels), [false, true, false, true, false, false]),
        (at(&old), [false, false, true, false, false, false]),
        // A search is in all the folders.
        (
            format!("{}&q=emma", at(&novels)),
            [false, false, true, false, true, true],
        ),
    ] {
        let shown = site.page(&path, &site.owner).await;
        assert_eq!(parts.map(|part| shown.contains(part)), expected, "{path}");
    }
    let top = site.page(&page, &site.member).await;
    assert!(top.contains(&to(&novels)) && top.contains(">1 folder · 1 item<"));
    assert!(
        site.page(&at(&old), &site.member)
            .await
            .contains(&to(&novels))
    );
    let item_page = format!("{page}/items/{}", hamlet.id);
    let shown = site.page(&item_page, &site.member).await;
    assert!(shown.contains(&to(&novels)));

    for folder in [UNKNOWN, &foreign_folder(&site).await, ""] {
        for path in [at(folder), format!("{}&q=hamlet", at(folder))] {
            let refused = site.get(&path, &site.owner).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
}

#[tokio::test]
async fn files_are_added_in_the_open_folder() {
    let mut site = Site::new().await;
    let storage = Storage::in_memory();
    site.family.app.state.storage = Some(storage.clone());
    let drawer = drawer(&site, Shared).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    let foreign = foreign_folder(&site).await;
    let page = format!("/drawers/{}", drawer.id);
    let upload = async |folder: &str| {
        let body = "--limit\r\nContent-Disposition: form-data; name=\"file\"; filename=\"Emma.txt\"\
                    \r\n\r\nx\r\n--limit--\r\n";
        let request = Request::post(format!("{page}/files?folder={folder}"))
            .header("sec-fetch-site", "same-origin")
            .header(header::COOKIE, &site.member)
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=limit")
            .body(Body::from(body));
        site.family.app.send(request.unwrap()).await
    };

    let inside = format!("{page}?folder={novels}");
    let form = format!("action=\"{page}/files?folder={novels}\"");
    assert!(site.page(&inside, &site.member).await.contains(&form));
    assert_eq!(location(&upload(&novels).await), inside);
    assert!(site.page(&inside, &site.member).await.contains(">Emma<"));
    for folder in [UNKNOWN, &foreign, ""] {
        let refused = upload(folder).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{folder}");
    }
    let items = site.family.app.number("SELECT COUNT(*) FROM drawer_items");
    assert_eq!((items.await, stored(&storage)), (1, 1));
}

#[tokio::test]
async fn folders_exist_only_for_those_who_see_their_drawer() {
    let site = Site::new().await;
    let family = &site.family;
    let drawer = drawer(&site, Private).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    share_with(family, &drawer.id, &[&family.member]).await;
    let path = format!("/drawers/{}?folder={novels}", drawer.id);
    site.page(&path, &site.member).await;
    // An admin sees no more than the others.
    let refused = site.get(&path, &site.admin).await;
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    let refused = site.get(&path, "").await;
    assert!(location(&refused).starts_with("/login"));
}

#[tokio::test]
async fn folders_are_organized_only_from_the_ai_apps() {
    let site = Site::new().await;
    let drawer = drawer(&site, Shared).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    let item = item_in(&site, &drawer, &novels, "Hamlet").await;
    let page = format!("/drawers/{}", drawer.id);
    let list = format!("{page}/folders");
    let one = format!("{list}/{novels}");
    let move_item = format!("{page}/items/{}/folder", item.id);
    for path in [&list, &one] {
        let refused = site.get(path, &site.owner).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let [rename, move_to, delete] = ["rename", "move", "delete"].map(|end| format!("{one}/{end}"));
    let fields = [("name", "New"), ("parent", ""), ("folder", "")];
    for path in [&list, &rename, &move_to, &delete, &move_item] {
        let refused = site.post(path, &site.owner, &fields).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
    }
    for path in [
        page.clone(),
        format!("{page}?folder={novels}"),
        format!("{page}/items/{}", item.id),
    ] {
        let shown = site.page(&path, &site.owner).await;
        assert!(
            !shown.contains(&list) && !shown.contains(&move_item),
            "{path}"
        );
    }
}

#[tokio::test]
async fn hostile_names_of_folders_are_shown_as_text() {
    let site = Site::new().await;
    let drawer = drawer(&site, Shared).await;
    let outer = folder(&site, &drawer, None, HOSTILE).await;
    let inner = folder(&site, &drawer, Some(&outer), HOSTILE).await;
    let item = item_in(&site, &drawer, &inner, "Hamlet").await;
    let page = format!("/drawers/{}", drawer.id);
    for path in [
        page.clone(),
        format!("{page}?folder={outer}"),
        format!("{page}?folder={inner}"),
        format!("{page}/items/{}", item.id),
    ] {
        let shown = site.page(&path, &site.owner).await;
        assert!(shown.contains("&#60;script&#62;"), "{path}");
        assert_clean(&path, &shown);
    }
}

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use mydrawers::{
    drawers::{
        folders, item_move, items,
        model::{
            Drawer, Folder, Item,
            Visibility::{self, Private, Shared},
        },
    },
    storage::Storage,
};

use crate::{
    common::{
        drawers::{add, new_drawer, share_with, stored, titled},
        form_as, location, text,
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
    let item = add(&site.family, owner, &drawer.id, titled(title)).await;
    let moved = item_move::move_one(db, owner, &drawer.id, &item.id, Some(folder_id)).await;
    moved.unwrap()
}

/// By name.
async fn all(site: &Site, drawer: &Drawer) -> Vec<Folder> {
    let all = folders::list(site.family.db(), &site.family.owner, &drawer.id).await;
    all.unwrap()
}

/// The folders of a drawer, as `name < parent`.
async fn tree(site: &Site, drawer: &Drawer) -> Vec<String> {
    let all = all(site, drawer).await;
    let name = |id: &String| &all.iter().find(|folder| folder.id == *id).unwrap().name;
    let rows = all.iter().map(|folder| match &folder.parent_id {
        Some(parent_id) => format!("{} < {}", folder.name, name(parent_id)),
        None => folder.name.clone(),
    });
    rows.collect()
}

#[tokio::test]
async fn a_member_creates_renames_moves_and_deletes_folders() {
    let site = Site::new().await;
    let member = &site.member;
    let drawer = drawer(&site, Shared).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    let list = format!("/drawers/{}/folders", drawer.id);
    let new = [("name", "Old"), ("parent", &*novels)];
    assert_eq!(site.submit(&list, member, &new).await, list);
    assert_eq!(tree(&site, &drawer).await, ["Novels", "Old < Novels"]);

    let path = format!("{list}/{}", all(&site, &drawer).await[1].id);
    assert!(site.page(&path, member).await.contains("Novels / Old"));
    for (action, fields, expected) in [
        (
            "rename",
            &[("name", "Classics")][..],
            &["Classics < Novels", "Novels"][..],
        ),
        ("move", &[("parent", "")], &["Classics", "Novels"]),
        ("delete", &[], &["Novels"]),
    ] {
        let form = format!("{path}/{action}");
        assert_eq!(site.submit(&form, member, fields).await, list);
        assert_eq!(tree(&site, &drawer).await, expected, "{action}");
    }
}

#[tokio::test]
async fn refused_changes_of_folders_say_why() {
    let site = Site::new().await;
    let drawer = drawer(&site, Shared).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    folder(&site, &drawer, Some(&novels), "Old").await;
    folder(&site, &drawer, None, "Poems").await;
    let before = tree(&site, &drawer).await;

    let list = format!("/drawers/{}/folders", drawer.id);
    let path = format!("{list}/{novels}");
    let selected = format!("<option value=\"{novels}\" selected>");
    let taken = "There is already a folder with this name here.";
    for (path, fields, reason) in [
        (
            list,
            &[("name", "old"), ("parent", &*novels)][..],
            // What was typed is not lost.
            &[taken, "value=\"old\"", &selected][..],
        ),
        (format!("{path}/rename"), &[("name", "Poems")], &[taken]),
        (
            format!("{path}/move"),
            &[("parent", &novels)],
            &["cannot be moved into itself"],
        ),
        (
            format!("{path}/delete"),
            &[],
            &["role=\"alert\">Only an empty folder can be deleted."],
        ),
    ] {
        let refused = site.post(&path, &site.member, fields).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY, "{path}");
        let page = text(refused).await;
        for expected in reason {
            assert!(page.contains(expected), "{path}: {expected}");
        }
    }
    assert_eq!(tree(&site, &drawer).await, before);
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
    item_in(&site, &drawer, &novels, "Hamlet").await;
    item_in(&site, &drawer, &old, "Emma").await;

    let to = |folder: &str| format!("href=\"{}\"", at(folder));
    let trash = format!("action=\"{page}/trash\"");
    let parts = [">Loose<", ">Hamlet<", ">Emma<", &to(&old), &trash];
    for (path, expected) in [
        (page.clone(), [true, false, false, false, true]),
        // In a folder, it would seem to move only the folder to the trash.
        (at(&novels), [false, true, false, true, false]),
        (at(&old), [false, false, true, false, false]),
        // A search is in all the folders.
        (
            format!("{}&q=emma", at(&novels)),
            [false, false, true, false, true],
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
async fn an_item_moves_between_folders_from_its_page() {
    let site = Site::new().await;
    let (db, owner, member) = (site.family.db(), &site.family.owner, &site.member);
    let drawer = drawer(&site, Shared).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    let item = add(&site.family, owner, &drawer.id, titled("Hamlet")).await;
    let path = format!("/drawers/{}/items/{}", drawer.id, item.id);
    let form = format!("{path}/folder");
    let action = format!("action=\"{form}\"");
    assert!(site.page(&path, member).await.contains(&action));

    for folder in [&*novels, ""] {
        let sent = site.submit(&form, member, &[("folder", folder)]).await;
        assert_eq!(sent, path);
        let moved = items::read(db, owner, &item.id).await.unwrap();
        assert_eq!(moved.folder_id.unwrap_or_default(), folder);
    }
    for folder in [UNKNOWN, &foreign_folder(&site).await] {
        let refused = site.post(&form, member, &[("folder", folder)]).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{folder}");
    }
}

#[tokio::test]
async fn folders_exist_only_for_those_who_see_their_drawer() {
    let site = Site::new().await;
    let family = &site.family;
    let drawer = drawer(&site, Private).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    let item = item_in(&site, &drawer, &novels, "Hamlet").await;
    share_with(family, &drawer.id, &[&family.member]).await;
    let page = format!("/drawers/{}", drawer.id);
    let path = format!("{page}/folders/{novels}");
    for path in [
        format!("{page}?folder={novels}"),
        format!("{page}/folders"),
        path.clone(),
    ] {
        site.page(&path, &site.member).await;
        // An admin sees no more than the others.
        let refused = site.get(&path, &site.admin).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        let refused = site.get(&path, "").await;
        assert!(location(&refused).starts_with("/login"), "{path}");
    }
    for (path, fields) in [
        (
            format!("{page}/folders"),
            &[("name", "New"), ("parent", "")][..],
        ),
        (format!("{path}/rename"), &[("name", "New")]),
        // The reason of a refusal would also be a page of the drawer.
        (format!("{path}/rename"), &[("name", "")]),
        (format!("{path}/move"), &[("parent", "")]),
        (format!("{path}/delete"), &[]),
        (
            format!("{page}/items/{}/folder", item.id),
            &[("folder", "")],
        ),
    ] {
        let refused = site.post(&path, &site.admin, fields).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        let refused = site.post(&path, "", fields).await;
        assert!(location(&refused).starts_with("/login"), "{path}");
        let mut foreign = form_as(&site.owner, &path, fields);
        let headers = foreign.headers_mut();
        headers.insert("sec-fetch-site", "cross-site".parse().unwrap());
        let refused = family.app.send(foreign).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(tree(&site, &drawer).await, ["Novels"]);
    let kept = items::read(family.db(), &family.owner, &item.id).await;
    assert_eq!(kept.unwrap().folder_id, Some(novels));

    // A folder exists only at the address of its own drawer.
    let path = format!("{page}/folders/{}", foreign_folder(&site).await);
    let refused = site.get(&path, &site.owner).await;
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn hostile_names_of_folders_are_shown_as_text() {
    let site = Site::new().await;
    let drawer = drawer(&site, Shared).await;
    let outer = folder(&site, &drawer, None, HOSTILE).await;
    let inner = folder(&site, &drawer, Some(&outer), HOSTILE).await;
    let item = item_in(&site, &drawer, &inner, "Hamlet").await;
    let page = format!("/drawers/{}", drawer.id);
    let list = format!("{page}/folders");
    for path in [
        page.clone(),
        format!("{page}?folder={outer}"),
        format!("{page}?folder={inner}"),
        list.clone(),
        format!("{list}/{inner}"),
        format!("{page}/items/{}", item.id),
    ] {
        let shown = site.page(&path, &site.owner).await;
        assert!(shown.contains("&#60;script&#62;"), "{path}");
        assert_clean(&path, &shown);
    }
    let fields = [("name", HOSTILE), ("parent", "")];
    let taken = site.post(&list, &site.owner, &fields).await;
    assert_eq!(taken.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_clean("taken", &text(taken).await);
}

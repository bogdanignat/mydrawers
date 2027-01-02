use axum::{
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use mydrawers::{
    drawers::{
        folders, item_move, items,
        model::{
            Drawer, Item, ItemUpdate,
            Visibility::{self, Private, Shared},
        },
    },
    storage::Storage,
};
use serde_json::{from_value, json};

use crate::{
    common::{
        drawers::{add, fields, new_drawer, share_with, stored, titled},
        form_as, location, text,
    },
    drawers::{UNKNOWN, spec},
    lists::content,
    markup::{HOSTILE, assert_clean},
    site::Site,
};

const GRID: &str = "aria-label=\"Folders\"";
const SEARCH: &str = "placeholder=\"Search this drawer\"";
const NOTHING: &str = "There is nothing in this drawer.";
const NO_ITEMS: &str = "There are no items in this folder.";

async fn drawer(site: &Site, visibility: Visibility) -> Drawer {
    let owner = &site.family.owner;
    new_drawer(&site.family, owner, visibility, spec("list", "slate")).await
}

async fn folder(site: &Site, drawer: &Drawer, parent_id: Option<&str>, name: &str) -> String {
    let (db, owner) = (site.family.db(), &site.family.owner);
    let created = folders::create(db, owner, &drawer.id, parent_id, name).await;
    created.unwrap().id
}

async fn item_in(site: &Site, drawer: &Drawer, folder_id: &str, title: &str) -> Item {
    let (db, owner) = (site.family.db(), &site.family.owner);
    let item = add(&site.family, owner, &drawer.id, titled(title)).await;
    let moved = item_move::move_one(db, owner, &drawer.id, &item.id, Some(folder_id)).await;
    moved.unwrap()
}

/// The folders of a drawer, as `name < parent`.
async fn tree(site: &Site, drawer: &Drawer) -> Vec<String> {
    let all = folders::list(site.family.db(), &site.family.owner, &drawer.id).await;
    let all = all.unwrap();
    let name = |id: &String| &all.iter().find(|folder| folder.id == *id).unwrap().name;
    let rows = all.iter().map(|folder| match &folder.parent_id {
        Some(parent_id) => format!("{} < {}", folder.name, name(parent_id)),
        None => folder.name.clone(),
    });
    rows.collect()
}

async fn id(site: &Site, drawer: &Drawer, name: &str) -> String {
    let all = folders::list(site.family.db(), &site.family.owner, &drawer.id).await;
    let mut all = all.unwrap().into_iter();
    all.find(|folder| folder.name == name).unwrap().id
}

/// The link above the heading.
fn assert_up_to(page: &str, href: &str, name: &str) {
    let (before, after) = content(page).split_once("Up to</span>").unwrap();
    let (_, link) = before.rsplit_once("<a ").unwrap();
    assert!(link.contains(&format!("href=\"{href}\"")), "{link}");
    let expected = format!(" <span class=\"truncate\">{name}<");
    assert!(after.starts_with(&expected), "{name}: {after}");
}

async fn assert_refused(site: &Site, path: &str, fields: &[(&str, &str)], reason: &str) {
    let refused = site.post(path, &site.member, fields).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY, "{path}");
    let page = text(refused).await;
    let (_, alert) = page.split_once("role=\"alert\">").unwrap();
    let (alert, _) = alert.split_once('<').unwrap();
    assert!(alert.contains(reason), "{path}: {alert}");
}

/// With one file for each name.
async fn upload(site: &Site, path: &str, cookie: &str, names: &[&str]) -> Response {
    let files = names.iter().map(|name| {
        format!(
            "--limit\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\nx\r\n"
        )
    });
    let body = format!("{}--limit--\r\n", files.collect::<String>());
    let request = Request::post(path)
        .header("sec-fetch-site", "same-origin")
        .header(header::COOKIE, cookie)
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=limit")
        .body(Body::from(body));
    site.family.app.send(request.unwrap()).await
}

#[tokio::test]
async fn a_member_creates_renames_moves_and_deletes_folders() {
    let site = Site::new().await;
    let member = &site.member;
    let drawer = drawer(&site, Shared).await;
    let page = format!("/drawers/{}", drawer.id);
    let list = format!("{page}/folders");

    let empty = site.page(&list, member).await;
    assert!(!empty.contains(GRID) && empty.contains("New folder"));
    assert_up_to(&empty, &page, "Books");

    let new = [("name", "Novels"), ("parent", "")];
    assert_eq!(site.submit(&list, member, &new).await, list);
    let novels = id(&site, &drawer, "Novels").await;
    let new = [("name", "Old"), ("parent", &*novels)];
    assert_eq!(site.submit(&list, member, &new).await, list);
    let old = id(&site, &drawer, "Old").await;
    let shown = site.page(&list, member).await;
    for folder in [&novels, &old] {
        assert!(shown.contains(&format!("href=\"{list}/{folder}\"")));
    }
    assert!(shown.contains(GRID) && shown.contains(">Novels / <"));

    let path = format!("{list}/{old}");
    let shown = site.page(&path, member).await;
    assert!(shown.contains("Novels / Old"));
    assert!(shown.contains(&format!("href=\"{page}?folder={old}\">Open folder<")));
    assert!(shown.contains(&format!("href=\"{list}\">All folders<")));
    // A folder cannot be inside itself or its subfolders, so these are not offered.
    let parent = site.page(&format!("{list}/{novels}"), member).await;
    assert!(!parent.contains("<option value=\"0"));

    let renamed = [("name", "Classics")];
    let back = site
        .submit(&format!("{path}/rename"), member, &renamed)
        .await;
    assert_eq!(back, list);
    assert_eq!(tree(&site, &drawer).await, ["Classics < Novels", "Novels"]);
    let back = site
        .submit(&format!("{path}/move"), member, &[("parent", "")])
        .await;
    assert_eq!(back, list);
    assert_eq!(tree(&site, &drawer).await, ["Classics", "Novels"]);
    let back = site.submit(&format!("{path}/delete"), member, &[]).await;
    assert_eq!(back, list);
    assert_eq!(tree(&site, &drawer).await, ["Novels"]);
    let gone = site.get(&path, member).await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn refused_changes_of_folders_say_why() {
    let site = Site::new().await;
    let drawer = drawer(&site, Shared).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    let old = folder(&site, &drawer, Some(&novels), "Old").await;
    folder(&site, &drawer, None, "Poems").await;
    let full = folder(&site, &drawer, None, "Full").await;
    item_in(&site, &drawer, &full, "Hamlet").await;
    let mut deepest = folder(&site, &drawer, None, "1").await;
    for name in ["2", "3", "4", "5", "6", "7", "8"] {
        deepest = folder(&site, &drawer, Some(&deepest), name).await;
    }
    let before = tree(&site, &drawer).await;

    let list = format!("/drawers/{}/folders", drawer.id);
    let taken = "There is already a folder with this name here.";
    let not_empty = "Only an empty folder can be deleted.";
    for (path, fields, reason) in [
        (
            list.clone(),
            &[("name", "novels"), ("parent", "")][..],
            taken,
        ),
        (
            list.clone(),
            &[("name", ""), ("parent", "")],
            "between 1 and 100 characters",
        ),
        (
            list.clone(),
            &[("name", "9"), ("parent", &deepest)],
            "at most 8 levels deep",
        ),
        (
            format!("{list}/{novels}/rename"),
            &[("name", "Poems")],
            taken,
        ),
        (
            format!("{list}/{novels}/move"),
            &[("parent", &old)],
            "cannot be moved into itself",
        ),
    ] {
        assert_refused(&site, &path, fields, reason).await;
    }
    // Because of a subfolder, then of an item.
    for id in [&novels, &full] {
        let path = format!("{list}/{id}/delete");
        assert_refused(&site, &path, &[], not_empty).await;
    }
    assert_eq!(tree(&site, &drawer).await, before);

    // What was typed is not lost.
    let fields = [("name", "novels"), ("parent", &*novels)];
    folder(&site, &drawer, Some(&novels), "Novels").await;
    let refused = text(site.post(&list, &site.member, &fields).await).await;
    assert!(refused.contains("value=\"novels\""));
    assert!(refused.contains(&format!("<option value=\"{novels}\" selected>")));
}

#[tokio::test]
async fn a_drawer_is_browsed_by_its_folders() {
    let site = Site::new().await;
    let (owner, member) = (&site.family.owner, &site.member);
    let drawer = drawer(&site, Shared).await;
    let page = format!("/drawers/{}", drawer.id);
    let at = |folder: &str| format!("{page}?folder={folder}");
    let empty = site.page(&page, member).await;
    assert!(empty.contains(NOTHING) && !empty.contains(GRID) && !empty.contains(SEARCH));
    assert!(empty.contains(&format!("href=\"{page}/folders\">Folders<")));

    let novels = folder(&site, &drawer, None, "Novels").await;
    let old = folder(&site, &drawer, Some(&novels), "Old").await;
    let shown = site.page(&page, member).await;
    assert!(shown.contains(GRID) && !shown.contains(NOTHING) && !shown.contains(SEARCH));
    let shown = site.page(&at(&novels), member).await;
    assert!(!shown.contains(NO_ITEMS) && !shown.contains(NOTHING));
    let shown = site.page(&at(&old), member).await;
    assert!(shown.contains(NO_ITEMS) && !shown.contains(NOTHING) && !shown.contains(GRID));

    add(&site.family, owner, &drawer.id, titled("Loose")).await;
    item_in(&site, &drawer, &novels, "Hamlet").await;
    for title in ["Emma", "Dune"] {
        item_in(&site, &drawer, &old, title).await;
    }
    let titles = [">Loose<", ">Hamlet<", ">Emma<", ">Dune<"];
    for (path, cards, expected) in [
        (
            page.clone(),
            &[(&novels, ">1 folder · 1 item<")][..],
            [true, false, false, false],
        ),
        (
            at(&novels),
            &[(&old, ">2 items<")],
            [false, true, false, false],
        ),
        (at(&old), &[], [false, false, true, true]),
    ] {
        let shown = site.page(&path, member).await;
        assert_clean(&path, &shown);
        assert_eq!(
            titles.map(|title| shown.contains(title)),
            expected,
            "{path}"
        );
        assert_eq!(shown.contains(GRID), !cards.is_empty(), "{path}");
        for (id, count) in cards {
            assert!(shown.contains(&format!("href=\"{}\"", at(id))), "{path}");
            assert!(shown.contains(count), "{path}");
        }
    }

    let top = site.page(&page, member).await;
    assert!(!top.contains("Up to</span>") && !top.contains("Edit folder"));
    let shown = site.page(&at(&novels), member).await;
    assert_up_to(&shown, &page, "Books");
    assert!(shown.contains(&format!("href=\"{page}/folders/{novels}\">Edit folder<")));
    assert!(shown.contains(&format!("href=\"{page}/folders\">Folders<")));
    let shown = site.page(&at(&old), member).await;
    assert_up_to(&shown, &at(&novels), "Novels");
    assert!(shown.contains(">Novels / Old</h1>"));

    // In a folder, it would seem to move only the folder to the trash.
    let trash = format!("action=\"{page}/trash\"");
    for (path, expected) in [
        (page.clone(), true),
        (at(&novels), false),
        (at(&old), false),
    ] {
        let shown = site.page(&path, &site.owner).await;
        assert_eq!(shown.contains(&trash), expected, "{path}");
    }

    // Also with a search, which is not in the folder.
    let other = self::drawer(&site, Shared).await;
    let foreign = folder(&site, &other, None, "Foreign").await;
    for folder in [UNKNOWN, &foreign, "", "x"] {
        for path in [at(folder), format!("{}&q=hamlet", at(folder))] {
            let refused = site.get(&path, &site.owner).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
}

#[tokio::test]
async fn a_search_is_in_all_the_folders_of_the_drawer() {
    let site = Site::new().await;
    let drawer = drawer(&site, Shared).await;
    let page = format!("/drawers/{}", drawer.id);
    let novels = folder(&site, &drawer, None, "Novels").await;
    let old = folder(&site, &drawer, Some(&novels), "Old").await;
    item_in(&site, &drawer, &novels, "Hamlet").await;
    item_in(&site, &drawer, &old, "Emma").await;

    // No item is directly in the drawer.
    for path in [page.clone(), format!("{page}?folder={novels}")] {
        assert!(site.page(&path, &site.member).await.contains(SEARCH));
    }
    for search in ["q=emma".to_owned(), format!("q=emma&folder={novels}")] {
        let shown = site.page(&format!("{page}?{search}"), &site.member).await;
        assert!(shown.contains(">Emma<") && !shown.contains(">Hamlet<"));
        assert!(shown.contains(&format!("href=\"{page}\">Show all<")));
        assert!(!shown.contains(GRID) && !shown.contains("Up to</span>"));
    }
    let none = site.page(&format!("{page}?q=nothing"), &site.member).await;
    assert!(none.contains("Nothing found for") && none.contains(SEARCH));
}

#[tokio::test]
async fn the_pages_of_a_folder_stay_in_it() {
    let site = Site::new().await;
    let (db, owner) = (site.family.db(), &site.family.owner);
    let drawer = drawer(&site, Private).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    folder(&site, &drawer, Some(&novels), "Old").await;
    for count in [50, 50, 1] {
        let new = (0..count).map(|_| (titled("Hamlet"), Some(novels.clone())));
        let created = items::create_with_folders(db, owner, &drawer.id, new.collect()).await;
        created.unwrap();
    }
    let first = format!("/drawers/{}?folder={novels}", drawer.id);
    let shown = site.page(&first, &site.owner).await;
    assert!(shown.contains(GRID));
    let older = format!("href=\"{first}&#38;page=2\">Older items<");
    assert!(shown.contains(&older), "{shown}");
    let shown = site.page(&format!("{first}&page=2"), &site.owner).await;
    assert_eq!(shown.matches(">Hamlet<").count(), 1);
    assert!(!shown.contains(GRID));
    assert!(shown.contains(&format!("href=\"{first}\">Newer items<")));
    let beyond = site.page(&format!("{first}&page=3"), &site.owner).await;
    assert!(beyond.contains(&format!("href=\"{first}\">Show newest items<")));
}

#[tokio::test]
async fn charts_are_only_at_the_top_level() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let view_spec = json!({
        "layout": "list",
        "fields": [{ "key": "cost", "label": "Cost", "kind": "number" }],
        "charts": [{ "field": "cost", "by": "due_on", "kind": "bar" }],
    });
    let view_spec = from_value(view_spec).unwrap();
    let drawer = new_drawer(family, owner, Private, view_spec).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    for (day, cost) in [("2026-01-05", "80"), ("2026-02-01", "30")] {
        let new = ItemUpdate {
            title: Some("Hamlet".to_owned()),
            due_on: Some(day.to_owned()),
            ..fields(&[("cost", cost)])
        };
        add(family, owner, &drawer.id, new).await;
    }
    let page = format!("/drawers/{}", drawer.id);
    assert!(site.page(&page, &site.owner).await.contains("<figure"));
    for query in [format!("folder={novels}"), "q=hamlet".to_owned()] {
        let shown = site.page(&format!("{page}?{query}"), &site.owner).await;
        assert!(!shown.contains("<figure"), "{query}");
    }
}

#[tokio::test]
async fn files_are_added_in_the_open_folder() {
    let mut site = Site::new().await;
    let storage = Storage::in_memory();
    site.family.app.state.storage = Some(storage.clone());
    let (db, owner) = (site.family.db(), &site.family.owner);
    let drawer = drawer(&site, Shared).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    let page = format!("/drawers/{}", drawer.id);
    let inside = format!("{page}?folder={novels}");

    for (path, form) in [
        (&page, format!("{page}/files")),
        (&inside, format!("{page}/files?folder={novels}")),
    ] {
        let shown = site.page(path, &site.member).await;
        assert!(shown.contains(&format!("action=\"{form}\"")), "{path}");
        let sent = upload(&site, &form, &site.member, &["Hamlet.txt", "Emma.txt"]).await;
        assert_eq!(sent.status(), StatusCode::SEE_OTHER, "{form}");
        assert_eq!(location(&sent), path);
        let shown = site.page(path, &site.member).await;
        assert!(shown.contains(">Hamlet<") && shown.contains(">Emma<"));
    }
    let counts = folders::item_counts(db, owner, &drawer.id).await.unwrap();
    assert_eq!(counts.get(&novels), Some(&2));
    assert_eq!(stored(&storage), 4);

    let other = self::drawer(&site, Shared).await;
    let foreign = folder(&site, &other, None, "Foreign").await;
    for folder in [UNKNOWN, &foreign, ""] {
        let form = format!("{page}/files?folder={folder}");
        let refused = upload(&site, &form, &site.member, &["Dune.txt"]).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{form}");
    }
    let items = site.family.app.number("SELECT COUNT(*) FROM drawer_items");
    assert_eq!(items.await, 4);
    assert_eq!(stored(&storage), 4);
}

#[tokio::test]
async fn an_item_moves_between_folders_from_its_page() {
    let site = Site::new().await;
    let member = &site.member;
    let drawer = drawer(&site, Shared).await;
    let page = format!("/drawers/{}", drawer.id);
    let item = add(
        &site.family,
        &site.family.owner,
        &drawer.id,
        titled("Hamlet"),
    )
    .await;
    let path = format!("{page}/items/{}", item.id);
    let form = format!("{path}/folder");
    let action = format!("action=\"{form}\"");

    let shown = site.page(&path, member).await;
    assert!(!shown.contains(&action));
    assert_up_to(&shown, &page, "Books");

    let novels = folder(&site, &drawer, None, "Novels").await;
    let old = folder(&site, &drawer, Some(&novels), "Old").await;
    let inside = format!("{page}?folder={old}");
    assert!(site.page(&path, member).await.contains(&action));
    assert_eq!(site.submit(&form, member, &[("folder", &old)]).await, path);
    let shown = site.page(&path, member).await;
    assert_clean(&path, &shown);
    assert_up_to(&shown, &inside, "Novels / Old");
    assert!(shown.contains(&format!("<option value=\"{old}\" selected>")));
    assert!(!site.page(&page, member).await.contains(">Hamlet<"));
    assert!(site.page(&inside, member).await.contains(">Hamlet<"));

    let other = self::drawer(&site, Shared).await;
    let foreign = folder(&site, &other, None, "Foreign").await;
    let elsewhere = format!("/drawers/{}/items/{}/folder", other.id, item.id);
    for (form, folder) in [
        (&form, UNKNOWN),
        (&form, &*foreign),
        (&elsewhere, &*foreign),
        (&elsewhere, ""),
    ] {
        let refused = site.post(form, member, &[("folder", folder)]).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{form} {folder}");
    }
    assert!(site.page(&inside, member).await.contains(">Hamlet<"));

    assert_eq!(site.submit(&form, member, &[("folder", "")]).await, path);
    assert_up_to(&site.page(&path, member).await, &page, "Books");
    assert!(site.page(&page, member).await.contains(">Hamlet<"));
    assert!(!site.page(&inside, member).await.contains(">Hamlet<"));
}

/// Every form about folders, with valid fields.
fn forms(page: &str, folder: &str, item: &str) -> Vec<(String, Vec<(&'static str, &'static str)>)> {
    let path = format!("{page}/folders/{folder}");
    vec![
        (
            format!("{page}/folders"),
            vec![("name", "New"), ("parent", "")],
        ),
        (format!("{path}/rename"), vec![("name", "New")]),
        // The reason of a refusal would also be a page of the drawer.
        (format!("{path}/rename"), vec![("name", "")]),
        (format!("{path}/move"), vec![("parent", "")]),
        (format!("{path}/delete"), vec![]),
        (format!("{page}/items/{item}/folder"), vec![("folder", "")]),
    ]
}

#[tokio::test]
async fn folders_exist_only_for_those_who_see_their_drawer() {
    let site = Site::new().await;
    let (family, app) = (&site.family, &site.family.app);
    let drawer = drawer(&site, Private).await;
    let novels = folder(&site, &drawer, None, "Novels").await;
    let old = folder(&site, &drawer, Some(&novels), "Old").await;
    let item = item_in(&site, &drawer, &novels, "Hamlet").await;
    let page = format!("/drawers/{}", drawer.id);
    let pages = [
        format!("{page}?folder={novels}"),
        format!("{page}/folders"),
        format!("{page}/folders/{old}"),
    ];
    let forms = forms(&page, &old, &item.id);
    share_with(family, &drawer.id, &[&family.member]).await;
    for path in &pages {
        site.page(path, &site.member).await;
        // An admin sees no more than the others.
        let refused = site.get(path, &site.admin).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        let refused = site.get(path, "").await;
        assert!(location(&refused).starts_with("/login"), "{path}");
    }
    for (path, fields) in &forms {
        let refused = site.post(path, &site.admin, fields).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        let refused = site.post(path, "", fields).await;
        assert!(location(&refused).starts_with("/login"), "{path}");
        let mut foreign = form_as(&site.owner, path, fields);
        let headers = foreign.headers_mut();
        headers.insert("sec-fetch-site", "cross-site".parse().unwrap());
        let refused = app.send(foreign).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{path}");
    }

    // A folder exists only at the address of its own drawer.
    let other = self::drawer(&site, Shared).await;
    let path = format!("/drawers/{}/folders/{old}", other.id);
    let refused = site.get(&path, &site.owner).await;
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    for (action, fields) in [
        ("rename", &[("name", "New")][..]),
        ("move", &[("parent", "")]),
        ("delete", &[]),
    ] {
        let refused = site
            .post(&format!("{path}/{action}"), &site.owner, fields)
            .await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{action}");
    }
    assert_eq!(tree(&site, &drawer).await, ["Novels", "Old < Novels"]);
    let kept = items::read(family.db(), &family.owner, &item.id).await;
    assert_eq!(kept.unwrap().folder_id, Some(novels));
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
        format!("{page}/folders"),
        format!("{page}/folders/{inner}"),
        format!("{page}/items/{}", item.id),
    ] {
        let shown = site.page(&path, &site.owner).await;
        assert!(shown.contains("&#60;script&#62;"), "{path}");
        assert_clean(&path, &shown);
    }
    let fields = [("name", HOSTILE), ("parent", "")];
    let taken = site
        .post(&format!("{page}/folders"), &site.owner, &fields)
        .await;
    assert_eq!(taken.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_clean("taken", &text(taken).await);
}

use axum::http::StatusCode;
use mydrawers::{
    drawers::{
        files::{self, NewFile},
        items,
        model::{
            Drawer, DrawerUpdate, Item, ItemUpdate, ViewSpec,
            Visibility::{self, Private, Shared},
        },
        service,
    },
    storage::Storage,
};
use serde_json::{from_value, json};

use crate::{
    common::{
        drawers::{PNG, add, fields, new_drawer, share_with, titled},
        form_as, location, text,
    },
    lists::content,
    markup::{HOSTILE, assert_clean},
    site::Site,
};

const LAYOUTS: [&str; 4] = ["shelf", "table", "list", "gallery"];
pub const UNKNOWN: &str = "0193f5a0-7c1e-7b52-8a4e-3f2d1c0b9a87";

pub fn spec(layout: &str, accent: &str) -> ViewSpec {
    let spec = json!({
        "layout": layout,
        "accent": accent,
        "fields": [
            { "key": "author", "label": "Author", "kind": "text" },
            { "key": "status", "label": "Status", "kind": "choice", "choices": ["To read", "Read"] },
            { "key": "bought", "label": "Bought", "kind": "date" },
            { "key": "place", "label": "Place", "kind": "text" },
        ],
        "subtitle": "author",
        "badge": "status",
        "columns": ["bought", "author"],
        "due_label": "Return by",
    });
    from_value(spec).unwrap()
}

/// A drawer of the owner with one book, which has a value in every field.
pub async fn books(site: &Site, visibility: Visibility, layout: &str) -> (Drawer, Item) {
    let (family, owner) = (&site.family, &site.family.owner);
    let drawer = new_drawer(family, owner, visibility, spec(layout, "violet")).await;
    let book = ItemUpdate {
        title: Some("Ion".to_owned()),
        notes: Some("Line 1\n<i>Line 2</i>".to_owned()),
        due_on: Some("2027-01-04".to_owned()),
        ..fields(&[
            ("author", "Liviu Rebreanu"),
            ("status", "To read"),
            ("bought", "2026-03-09"),
            ("place", "Attic"),
        ])
    };
    let item = add(family, owner, &drawer.id, book).await;
    (drawer, item)
}

/// The pages of the drawer and of the item.
fn pages(drawer_id: &str, item_id: &str) -> [String; 2] {
    let drawer = format!("/drawers/{drawer_id}");
    let item = format!("{drawer}/items/{item_id}");
    [drawer, item]
}

/// The forms that delete them.
fn forms(drawer_id: &str, item_id: &str) -> [String; 2] {
    pages(drawer_id, item_id).map(|page| format!("{page}/delete"))
}

/// How many drawers and items there are.
async fn stored(site: &Site) -> [i64; 2] {
    let app = &site.family.app;
    [
        app.number("SELECT COUNT(*) FROM drawers").await,
        app.number("SELECT COUNT(*) FROM drawer_items").await,
    ]
}

#[tokio::test]
async fn every_layout_shows_its_fields() {
    let site = Site::new().await;
    let shown = [
        "Liviu Rebreanu|To read|Return by 4 Jan 2027",
        ">Bought<|>Author<|>Return by<|9 Mar 2026|Liviu Rebreanu|4 Jan 2027",
        "Liviu Rebreanu|To read|Return by 4 Jan 2027|Bought: 9 Mar 2026|Place: Attic",
        "To read|Return by 4 Jan 2027",
    ];
    // Only on the page of the item.
    let hidden = [
        "9 Mar 2026|Attic",
        "To read|Attic",
        "Author:|Status:",
        "Liviu Rebreanu|9 Mar 2026|Attic",
    ];
    for ((layout, shown), hidden) in LAYOUTS.into_iter().zip(shown).zip(hidden) {
        let (drawer, item) = books(&site, Shared, layout).await;
        let [path, item_path] = pages(&drawer.id, &item.id);
        let page = site.page(&path, &site.member).await;
        assert_clean(layout, &page);
        assert_eq!(page.contains("<table"), layout == "table", "{layout}");
        let page = content(&page);
        assert!(page.contains(&format!("href=\"{item_path}\">Ion<")));
        for text in shown.split('|') {
            assert!(page.contains(text), "{layout}: {text}");
        }
        for text in hidden.split('|') {
            assert!(!page.contains(text), "{layout}: {text}");
        }
    }
}

#[tokio::test]
async fn any_color_is_drawn_with_a_visible_icon_on_it() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    for (layout, color, on_it) in [
        ("shelf", "#c2410c", "dark"),
        ("gallery", "#ffff00", "light"),
    ] {
        let drawer = new_drawer(family, owner, Private, spec(layout, color)).await;
        add(family, owner, &drawer.id, titled("Ion")).await;
        for path in ["/", &format!("/drawers/{}", drawer.id)] {
            let page = site.page(path, &site.owner).await;
            assert_clean(path, &page);
            let (before, _) = page.split_once(&format!("fill=\"{color}\"")).unwrap();
            let (_, class) = before.rsplit_once("text-on-").unwrap();
            assert!(class.starts_with(on_it), "{color} {path}");
        }
    }
}

#[tokio::test]
async fn what_a_drawer_does_not_say_has_a_default() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let mut view_spec = spec("table", "slate");
    view_spec.columns.clear();
    view_spec.due_label = None;
    let drawer = new_drawer(family, owner, Private, view_spec).await;
    let item = add(family, owner, &drawer.id, titled("Ion")).await;
    let [path, item_path] = pages(&drawer.id, &item.id);
    let page = site.page(&path, &site.owner).await;
    for label in ["Author", "Status", "Bought", "Place"] {
        assert!(page.contains(&format!(">{label}</th>")), "{label}");
    }
    // Nothing has a date yet.
    assert!(!page.contains(">Due</th>"));
    let page = site.page(&item_path, &site.owner).await;
    assert_eq!(page.matches(">Not set<").count(), 4);

    let new = ItemUpdate {
        due_on: Some("2027-01-04".to_owned()),
        ..titled("Emma")
    };
    let item = add(family, owner, &drawer.id, new).await;
    let [_, item_path] = pages(&drawer.id, &item.id);
    assert!(site.page(&path, &site.owner).await.contains(">Due</th>"));
    let page = site.page(&item_path, &site.owner).await;
    assert!(page.contains(">Due 4 Jan 2027<"));
}

#[tokio::test]
async fn an_item_shows_everything_in_it() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let [path, item_path] = pages(&drawer.id, &item.id);
    let page = site.page(&item_path, &site.member).await;
    for text in [
        "Liviu Rebreanu",
        "To read",
        "9 Mar 2026",
        "Attic",
        "Return by 4 Jan 2027",
        "whitespace-pre-wrap\">Line 1\n&#60;i&#62;Line 2&#60;/i&#62;</p>",
        "changed by Ana, <time",
    ] {
        assert!(content(&page).contains(text), "{text}");
    }
    // The way back.
    assert!(page.contains(&format!("href=\"{path}\">Books</a>")));
}

#[tokio::test]
async fn removed_fields_are_not_shown() {
    let site = Site::new().await;
    let (db, owner) = (site.family.db(), &site.family.owner);
    for layout in LAYOUTS {
        let (drawer, item) = books(&site, Shared, layout).await;
        let view_spec = json!({
            "layout": layout,
            "fields": [{ "key": "place", "label": "Place", "kind": "text" }],
        });
        let update = DrawerUpdate {
            view_spec: Some(from_value(view_spec).unwrap()),
            ..DrawerUpdate::default()
        };
        let updated = service::update(db, owner, &drawer.id, drawer.version, update).await;
        updated.unwrap();
        for path in pages(&drawer.id, &item.id) {
            let page = site.page(&path, &site.owner).await;
            assert!(content(&page).contains(">Ion<"), "{layout}");
            for removed in ["Rebreanu", "To read", "9 Mar 2026"] {
                assert!(!page.contains(removed), "{layout} {path}: {removed}");
            }
        }
    }
}

#[tokio::test]
async fn a_search_shows_only_the_items_with_its_words() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let (drawer, _) = books(&site, Shared, "shelf").await;
    add(family, owner, &drawer.id, titled("Emma")).await;
    let path = format!("/drawers/{}", drawer.id);
    for (query, expected) in [
        ("", [true, true]),
        ("rebreanu+ION", [true, false]),
        ("nothing", [false, false]),
    ] {
        let page = site.page(&format!("{path}?q={query}"), &site.member).await;
        let shown = [">Ion<", ">Emma<"].map(|title| content(&page).contains(title));
        assert_eq!(shown, expected, "{query}");
    }
    let long = format!("{path}?q={}", "x".repeat(201));
    let refused = site.get(&long, &site.member).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(text(refused).await.contains("at most 200 characters"));
}

#[tokio::test]
async fn a_long_drawer_says_that_it_has_more() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let drawer = new_drawer(family, owner, Private, spec("list", "slate")).await;
    let path = format!("/drawers/{}", drawer.id);
    let empty = site.page(&path, &site.owner).await;
    assert!(content(&empty).contains("There is nothing in this drawer."));
    for _ in 0..2 {
        let new = (0..50).map(|_| titled("Ion")).collect();
        let created = items::create(family.db(), owner, &drawer.id, new).await;
        created.unwrap();
    }
    let more = "Only the 100 most recently changed are shown.";
    assert!(!site.page(&path, &site.owner).await.contains(more));
    add(family, owner, &drawer.id, titled("Emma")).await;
    assert!(site.page(&path, &site.owner).await.contains(more));
}

#[tokio::test]
async fn private_drawers_of_others_do_not_exist() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Private, "shelf").await;
    let before = stored(&site).await;
    for cookie in [&site.member, &site.admin] {
        let (known, unknown) = (pages(&drawer.id, &item.id), pages(UNKNOWN, UNKNOWN));
        for (path, unknown) in known.iter().zip(&unknown) {
            let refused = site.get(path, cookie).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
            let unknown = site.get(unknown, cookie).await;
            assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
            assert_eq!(text(refused).await, text(unknown).await, "{path}");
        }
        for path in forms(&drawer.id, &item.id) {
            let refused = site.post(&path, cookie, &[]).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
    assert_eq!(stored(&site).await, before);
}

#[tokio::test]
async fn only_the_chosen_members_see_a_private_drawer() {
    let mut site = Site::new().await;
    let storage = Storage::in_memory();
    site.family.app.state.storage = Some(storage.clone());
    let (family, member) = (&site.family, &site.family.member);
    let (drawer, item) = books(&site, Private, "shelf").await;
    let [page, item_page] = pages(&drawer.id, &item.id);
    assert!(site.page(&page, &site.owner).await.contains(">Private<"));
    share_with(family, &drawer.id, &[member]).await;

    let (_, session) = site.member.split_once('=').unwrap();
    let (db, file) = (family.db(), NewFile::new("Ion.png", PNG.into()));
    let (session, drawer_id) = (Some(session), &drawer.id);
    let added = files::upload(db, &storage, member, session, drawer_id, &item.id, file).await;
    added.unwrap();
    let file = files::list_for_item(db, member, &item.id).await.unwrap();
    let file = format!("/files/{}", file[0].id);
    let paths = [&page, &item_page, &file, &format!("{file}/image")];
    for path in paths {
        let shown = site.get(path, &site.member).await;
        assert_eq!(shown.status(), StatusCode::OK, "{path}");
        let refused = site.get(path, &site.admin).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
    }

    share_with(family, &drawer.id, &[member, &family.admin]).await;
    let [form, _] = forms(&drawer.id, &item.id);
    for (cookie, by) in [
        (&site.owner, "Shared by you"),
        (&site.member, "Shared by Ana"),
        (&site.admin, "Shared by Ana"),
    ] {
        let shown = site.page(&page, cookie).await;
        assert!(shown.contains(by) && shown.contains(">with Ion, Maria<"));
        assert!(!shown.contains(">Private<"));
        let can_delete = shown.contains(&format!("action=\"{form}\""));
        assert_eq!(can_delete, cookie == &site.owner);
    }
    let refused = site.post(&form, &site.admin, &[]).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);

    share_with(family, &drawer.id, &[]).await;
    for path in paths {
        for cookie in [&site.member, &site.admin] {
            let refused = site.get(path, cookie).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
}

#[tokio::test]
async fn an_item_exists_only_in_its_own_drawer() {
    let site = Site::new().await;
    let (private, hidden) = books(&site, Private, "shelf").await;
    let (shared, item) = books(&site, Shared, "shelf").await;
    let before = stored(&site).await;
    for (drawer, item) in [(&private, &item), (&shared, &hidden)] {
        // The owner sees both drawers.
        for cookie in [&site.owner, &site.member] {
            let [_, page] = pages(&drawer.id, &item.id);
            let refused = site.get(&page, cookie).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND);
            let [_, form] = forms(&drawer.id, &item.id);
            let refused = site.post(&form, cookie, &[]).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND);
        }
    }
    assert_eq!(stored(&site).await, before);
}

#[tokio::test]
async fn a_member_deletes_items_but_not_the_drawers_of_others() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let [page, item_page] = pages(&drawer.id, &item.id);
    let [delete_drawer, delete_item] = forms(&drawer.id, &item.id);
    let action = format!("action=\"{delete_drawer}\"");

    let shown = site.page(&page, &site.member).await;
    assert!(!shown.contains(&action) && !shown.contains("Delete drawer"));
    let refused = site.post(&delete_drawer, &site.member, &[]).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert_eq!(stored(&site).await, [1, 1]);

    let shown = site.page(&item_page, &site.member).await;
    assert!(shown.contains(&format!("action=\"{delete_item}\"")));
    let target = site.submit(&delete_item, &site.member, &[]).await;
    assert_eq!(target, page);
    assert_eq!(stored(&site).await, [1, 0]);

    // The owner, then an admin.
    for cookie in [&site.owner, &site.admin] {
        let (drawer, item) = books(&site, Shared, "shelf").await;
        let [page, _] = pages(&drawer.id, &item.id);
        let [form, _] = forms(&drawer.id, &item.id);
        let shown = site.page(&page, cookie).await;
        assert!(shown.contains(&format!("action=\"{form}\"")));
        assert_eq!(site.submit(&form, cookie, &[]).await, "/");
        let gone = site.get(&page, cookie).await;
        assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    }
    assert_eq!(stored(&site).await, [1, 0]);
}

#[tokio::test]
async fn nothing_is_deleted_without_a_valid_session() {
    let site = Site::new().await;
    let app = &site.family.app;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    for path in forms(&drawer.id, &item.id) {
        for cookie in ["", "mydrawers_session=x"] {
            let refused = site.post(&path, cookie, &[]).await;
            assert_eq!(refused.status(), StatusCode::SEE_OTHER, "{path}");
            assert!(location(&refused).starts_with("/login"), "{path}");
        }

        let mut foreign = form_as(&site.owner, &path, &[]);
        let headers = foreign.headers_mut();
        headers.insert("sec-fetch-site", "cross-site".parse().unwrap());
        let refused = app.send(foreign).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{path}");

        let disable = "UPDATE users SET disabled_at = 1 WHERE name = 'Ana'";
        let refused = app.post_overtaken(&site.owner, &path, &[], disable).await;
        // On a slow machine, she may already be signed out.
        let is_refused =
            refused.status() == StatusCode::FORBIDDEN || location(&refused).starts_with("/login");
        assert!(is_refused, "{path}: {}", refused.status());
        let refused = site.post(&path, &site.owner, &[]).await;
        assert!(location(&refused).starts_with("/login"), "{path}");
        app.execute("UPDATE users SET disabled_at = NULL").await;
    }
    assert_eq!(stored(&site).await, [1, 1]);
}

#[tokio::test]
async fn hostile_text_is_shown_as_text() {
    let site = Site::new().await;
    let db = site.family.db();
    let mut owner = site.family.owner.clone();
    owner.label = HOSTILE.to_owned();
    let search = "?q=%22%3E%3Cscript%3Ealert(1)%3C/script%3E%3Cb%20style=x%3E";
    for layout in LAYOUTS {
        let view_spec = json!({
            "layout": layout,
            "fields": [
                { "key": "a", "label": "<script>a</script>", "kind": "text" },
                { "key": "b", "label": "<script>b</script>", "kind": "text" },
                { "key": "c", "label": "<script>c</script>", "kind": "text" },
            ],
            "subtitle": "a",
            "badge": "b",
            "due_label": "<b style=x><script>",
        });
        let view_spec = from_value(view_spec).unwrap();
        let name = "\"><script>x</script><b style=\"x\">";
        let drawer = service::create(db, &owner, name, Shared, view_spec).await;
        let drawer = drawer.unwrap();
        let new = ItemUpdate {
            title: Some(HOSTILE.to_owned()),
            notes: Some(HOSTILE.to_owned()),
            due_on: Some("2027-01-04".to_owned()),
            ..fields(&["a", "b", "c"].map(|key| (key, HOSTILE)))
        };
        let item = add(&site.family, &owner, &drawer.id, new).await;
        let [path, item_path] = pages(&drawer.id, &item.id);
        let searched = format!("{path}{search}");
        for path in ["/", &path, &item_path, &searched] {
            let page = site.page(path, &site.owner).await;
            assert!(page.contains("&#60;script&#62;"), "{layout} {path}");
            assert_clean(path, &page);
        }
    }
}

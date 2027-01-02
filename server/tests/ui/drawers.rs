use axum::http::StatusCode;
use mydrawers::{
    drawers::{
        files::{self, NewFile, Via},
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
use url::form_urlencoded::Serializer;

use crate::{
    common::{
        drawers::{PNG, add, fields, new_drawer, share_with, titled},
        form_as, location, text,
    },
    lists::content,
    markup::{HOSTILE, assert_clean},
    site::Site,
};

const TRASH: &str = "/drawers/trash";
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

/// The forms that move them to the trash.
fn forms(drawer_id: &str, item_id: &str) -> [String; 2] {
    pages(drawer_id, item_id).map(|page| format!("{page}/trash"))
}

/// How many drawers and items there are outside the trash.
async fn stored(site: &Site) -> [i64; 2] {
    let app = &site.family.app;
    [
        app.number("SELECT COUNT(*) FROM drawers WHERE trashed_at IS NULL")
            .await,
        app.number(
            "SELECT COUNT(*) FROM drawer_items JOIN drawers ON drawers.id = drawer_id
             WHERE drawers.trashed_at IS NULL AND drawer_items.trashed_at IS NULL",
        )
        .await,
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
        "<p>Line 1<br>\n&lt;i&gt;Line 2&lt;/i&gt;</p>",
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
    let dated = |title: &str, day| ItemUpdate {
        title: Some(title.to_owned()),
        ..fields(&[("bought", day)])
    };
    add(family, owner, &drawer.id, dated("Emma", "2027-01-04")).await;
    for count in [50, 49] {
        let new = (0..count).map(|_| dated("Ion", "2026-03-09")).collect();
        let created = items::create(family.db(), owner, &drawer.id, new).await;
        created.unwrap();
    }
    let full = site.page(&path, &site.owner).await;
    assert!(!content(&full).contains("aria-label=\"Pages\""));
    add(family, owner, &drawer.id, titled("Undated")).await;

    // The last changed first, then those with the newest date first.
    for (newest_by, first, last) in [
        (None, "Undated", "Emma"),
        (Some("bought"), "Emma", "Undated"),
    ] {
        let update = DrawerUpdate {
            view_spec: Some(ViewSpec {
                newest_by: newest_by.map(str::to_owned),
                ..spec("list", "slate")
            }),
            ..DrawerUpdate::default()
        };
        let version = service::read(family.db(), owner, &drawer.id).await;
        let version = version.unwrap().version;
        let updated = service::update(family.db(), owner, &drawer.id, version, update).await;
        updated.unwrap();

        let page = site.page(&path, &site.owner).await;
        let shown = titles(&page);
        assert_eq!((shown.len(), shown[0], shown[99]), (100, first, "Ion"));
        assert_eq!(link(&page, "Older items"), Some(format!("{path}?page=2")));
        assert_eq!(link(&page, "Newer items"), None);
        let page = site.page(&format!("{path}?page=2"), &site.owner).await;
        assert_eq!(titles(&page), [last]);
        assert_eq!(link(&page, "Newer items").as_ref(), Some(&path));
        assert_eq!(link(&page, "Older items"), None);
    }

    // The last one is the largest that is accepted.
    for number in ["3", "4294967295"] {
        let address = format!("{path}?page={number}&q=ion");
        let page = site.page(&address, &site.owner).await;
        assert!(content(&page).contains("There are no items on this page."));
        let first = link(&page, "Show newest items");
        assert_eq!(first, Some(format!("{path}?q=ion")), "{number}");
    }
    let refused = site.get(&format!("{path}?page=x"), &site.owner).await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_pages_of_a_drawer_keep_the_search() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let drawer = new_drawer(family, owner, Private, spec("list", "slate")).await;
    for (count, title) in [(1, "Emma"), (50, HOSTILE), (50, HOSTILE), (1, HOSTILE)] {
        let new = (0..count).map(|_| titled(title)).collect();
        let created = items::create(family.db(), owner, &drawer.id, new).await;
        created.unwrap();
    }
    let path = format!("/drawers/{}", drawer.id);
    let query = Serializer::new(String::new())
        .append_pair("q", HOSTILE)
        .finish();
    let first = format!("{path}?{query}");
    let second = format!("{path}?page=2&{query}");

    let page = site.page(&first, &site.owner).await;
    assert_clean(&first, &page);
    assert_eq!(link(&page, "Older items").as_ref(), Some(&second));
    let page = site.page(&second, &site.owner).await;
    assert_clean(&second, &page);
    // Without the one that does not match.
    assert_eq!(titles(&page).len(), 1);
    assert_eq!(link(&page, "Newer items"), Some(first));
}

/// Of the items on the page of a drawer with the layout `list`, in their order.
fn titles(page: &str) -> Vec<&str> {
    let items = content(page).split("after:inset-0\"").skip(1);
    let titles = items.map(|item| item.split(['>', '<']).nth(1).unwrap());
    titles.collect()
}

/// Where the link with this text leads.
fn link(page: &str, label: &str) -> Option<String> {
    let (before, _) = content(page).split_once(&format!("\">{label}</a>"))?;
    let (_, href) = before.rsplit_once("href=\"")?;
    Some(href.replace("&#38;", "&"))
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
    share_with(family, &drawer.id, &[member]).await;

    let (_, session) = site.member.split_once('=').unwrap();
    let (db, file) = (family.db(), NewFile::new("Ion.png", PNG.into()));
    let (via, drawer_id) = (Via::Browser(Some(session)), &drawer.id);
    let added = files::upload(db, &storage, member, via, drawer_id, &item.id, file).await;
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

    share_with(family, &drawer.id, &[]).await;
    for path in paths {
        let refused = site.get(path, &site.member).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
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
async fn a_member_moves_items_to_the_trash_but_not_the_drawers_of_others() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let [page, item_page] = pages(&drawer.id, &item.id);
    let [trash_drawer, trash_item] = forms(&drawer.id, &item.id);
    let action = format!("action=\"{trash_drawer}\"");
    let owner = &site.family.owner.user.name;

    let shown = site.page(&page, &site.member).await;
    assert!(!shown.contains(&action) && !shown.contains("Move drawer to trash"));
    assert!(!shown.contains(TRASH));
    let refused = site.post(&trash_drawer, &site.member, &[]).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert_eq!(stored(&site).await, [1, 1]);

    let shown = site.page(&item_page, &site.member).await;
    assert!(shown.contains(&format!("action=\"{trash_item}\"")));
    assert!(shown.contains(">Move item to trash<") && shown.contains(">Move this item to trash<"));
    let question = format!("Only its owner, {owner}, can restore it from the trash.");
    assert!(shown.contains(&question));
    let shown = site.page(&item_page, &site.owner).await;
    assert!(shown.contains("You can restore it from the trash of your drawers."));
    assert!(!shown.contains("Only its owner"));
    let target = site.submit(&trash_item, &site.member, &[]).await;
    assert_eq!(target, page);
    assert_eq!(stored(&site).await, [1, 0]);

    let by_owner = "You can restore it from the trash, as a private drawer.".to_owned();
    let by_admin = format!("Only its owner, {owner}, can restore it, as a private drawer.");
    for (cookie, restore) in [(&site.owner, by_owner), (&site.admin, by_admin)] {
        let (drawer, item) = books(&site, Shared, "shelf").await;
        let [page, _] = pages(&drawer.id, &item.id);
        let [form, _] = forms(&drawer.id, &item.id);
        let shown = site.page(&page, cookie).await;
        assert!(shown.contains(&format!("action=\"{form}\"")));
        let name = &drawer.name;
        let question =
            format!("Move the whole drawer “{name}” and all its items to the trash? {restore}");
        assert!(shown.contains(&question), "{question}");
        // The trash of an admin never has the drawers of others.
        assert_eq!(shown.contains(TRASH), *cookie == site.owner);
        assert_eq!(site.submit(&form, cookie, &[]).await, "/");
        let gone = site.get(&page, cookie).await;
        assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    }
    assert_eq!(stored(&site).await, [1, 0]);
}

#[tokio::test]
async fn only_the_owner_restores_and_deletes_from_the_trash() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let [page, item_page] = &pages(&drawer.id, &item.id);

    // The item is moved by a member, the drawer by an admin.
    for (path, cookie, title, back) in [
        (item_page, &site.member, ">Ion<", "changed by Ana"),
        (page, &site.admin, ">Books<", ">Private<"),
    ] {
        site.submit(&format!("{path}/trash"), cookie, &[]).await;
        let (restore, delete) = (format!("{path}/restore"), format!("{path}/delete"));
        for cookie in [&site.member, &site.admin] {
            let shown = site.page(TRASH, cookie).await;
            assert!(shown.contains("The trash is empty."), "{path}");
            for form in [&restore, &delete] {
                let refused = site.post(form, cookie, &[]).await;
                assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{form}");
            }
        }
        let shown = site.page(TRASH, &site.owner).await;
        assert!(shown.contains(title), "{path}");
        for form in [&restore, &delete] {
            assert!(shown.contains(&format!("action=\"{form}\"")), "{form}");
        }
        assert_eq!(site.submit(&restore, &site.owner, &[]).await, *path);
        assert!(site.page(path, &site.owner).await.contains(back), "{path}");
    }

    for path in [item_page, page] {
        site.submit(&format!("{path}/trash"), &site.owner, &[])
            .await;
        let delete = format!("{path}/delete");
        assert_eq!(site.submit(&delete, &site.owner, &[]).await, TRASH);
    }
    let left = "SELECT (SELECT COUNT(*) FROM drawers) + (SELECT COUNT(*) FROM drawer_items)";
    assert_eq!(site.family.app.number(left).await, 0);
}

#[tokio::test]
async fn the_oldest_items_in_the_trash_are_on_the_next_page() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let drawer = new_drawer(family, owner, Private, spec("list", "slate")).await;
    add(family, owner, &drawer.id, titled("Emma")).await;
    for _ in 0..2 {
        let new = (0..50).map(|_| titled("Ion")).collect();
        let created = items::create(family.db(), owner, &drawer.id, new).await;
        created.unwrap();
    }
    let trash_items = "UPDATE drawer_items SET trashed_at = 1 + (title = 'Ion')";
    family.app.execute(trash_items).await;

    let first = site.page(TRASH, &site.owner).await;
    assert_eq!(first.matches(">Ion<").count(), 100);
    assert!(!first.contains(">Emma<"));
    let older = first.split(&format!("href=\"{TRASH}?cursor=")).nth(1);
    let older = older.unwrap().split('"').next().unwrap();
    let last = site
        .page(&format!("{TRASH}?cursor={older}"), &site.owner)
        .await;
    assert!(last.contains(">Emma<") && !last.contains(">Ion<"));

    let invalid = site.get(&format!("{TRASH}?cursor=x"), &site.owner).await;
    assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn nothing_moves_or_is_deleted_without_a_valid_session() {
    let site = Site::new().await;
    let app = &site.family.app;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let pages = pages(&drawer.id, &item.id);
    let forms = pages.iter().flat_map(|page| {
        let actions = ["trash", "restore", "delete"];
        actions.map(|action| format!("{page}/{action}"))
    });
    for path in forms {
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
    // First the items, then the drawers.
    for sql in [
        "UPDATE drawer_items SET trashed_at = 1",
        "UPDATE drawers SET trashed_at = 1",
    ] {
        site.family.app.execute(sql).await;
        let page = site.page(TRASH, &site.owner).await;
        assert!(page.contains("&#60;script&#62;"), "{sql}");
        assert_clean(TRASH, &page);
    }
}

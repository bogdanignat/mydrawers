//! No page may contain inline scripts or styles, neither its own nor someone's text.

use axum::http::StatusCode;
use mydrawers::{
    notes::{
        folders,
        model::{Actor, NewNote, Visibility},
        service, trash,
    },
    tasks::{self, lists, model::TaskUpdate},
};

use crate::{
    common::{TestApp, family::through_mcp, text},
    site::Site,
};

pub const HOSTILE: &str = "\"'><script>alert(1)</script><b style=\"x\" onclick=y hx-on:x=\"y\">";
const HOSTILE_TAG: &str = "\"'><script>x</script><b style=\"x\">";

/// Checks every tag of the page. Text that was escaped has no tags.
pub fn assert_clean(name: &str, html: &str) {
    let mut tags = 0;
    for tag in html.split('<').skip(1) {
        let (tag, after) = tag.split_once('>').unwrap_or((tag, ""));
        // Without the values of the attributes.
        let names: String = tag.split('"').step_by(2).collect();
        let mut names = names.split_whitespace();
        let element = names.next().unwrap_or_default();
        if element == "script" {
            assert!(tag.starts_with("script src=\"/static/"), "{name}: {tag}");
            assert!(after.is_empty(), "{name}: {after}");
        }
        assert!(
            !matches!(element, "style" | "b" | "iframe"),
            "{name}: {tag}"
        );
        for attribute in names {
            let inline = ["style", "on", "hx-on", "data-hx-on"];
            let inline = inline.iter().any(|start| attribute.starts_with(start));
            assert!(!inline, "{name}: {tag}");
        }
        tags += 1;
    }
    assert!(tags > 0, "{name}");
}

#[tokio::test]
async fn hostile_text_is_shown_as_text_on_every_page() {
    let site = Site::new().await;
    let family = &site.family;
    let rename = sqlx::query("UPDATE users SET name = ?").bind(HOSTILE);
    rename.execute(family.db()).await.unwrap();
    let hostile = |actor: &Actor| Actor {
        label: HOSTILE.to_owned(),
        ..actor.clone()
    };
    let owner = hostile(&family.owner);

    let folder = folders::create(family.db(), &owner, None, HOSTILE).await;
    let folder = folder.unwrap().id;
    let create = async |visibility| {
        let note = NewNote {
            title: HOSTILE.to_owned(),
            content_md: format!("{HOSTILE} [x](javascript:alert(1)) needle {HOSTILE}"),
            folder_id: Some(folder.clone()),
            visibility,
            tags: vec![HOSTILE_TAG.to_owned()],
        };
        let note = service::create(family.db(), &owner, note).await;
        note.unwrap().info.id
    };
    let id = create(Visibility::Shared).await;
    let assistant = hostile(&through_mcp(&family.member));
    family
        .write(&assistant, &id, "Rewritten needle")
        .await
        .unwrap();
    family
        .write(&owner, &id, &format!("{HOSTILE} needle"))
        .await
        .unwrap();
    let trashed = create(Visibility::Shared).await;
    trash::put(family.db(), &owner, &trashed).await.unwrap();

    let list = lists::create(
        family.db(),
        &owner,
        HOSTILE,
        Visibility::Shared,
        tasks::model::ListKind::Todo,
        Vec::new(),
    );
    let list = list.await.unwrap().id;
    let task = TaskUpdate {
        title: Some(HOSTILE.to_owned()),
        details: Some(HOSTILE.to_owned()),
        assigned_to: Some(owner.user.id.clone()),
        ..TaskUpdate::default()
    };
    let created = tasks::service::create(family.db(), &owner, &list, vec![task]).await;
    created.unwrap();

    let notes = site.page("/notes", &site.owner).await;
    let tag = notes.split("href=\"/notes?tag=").nth(1).unwrap();
    let tag = tag.split('"').next().unwrap();
    for path in [
        "/".to_owned(),
        "/notes".to_owned(),
        "/notes?shared=1".to_owned(),
        format!("/notes?folder={folder}"),
        format!("/notes?tag={tag}"),
        "/search?q=needle".to_owned(),
        "/search?q=%22%3E%3Cscript%3Ealert(1)%3C/script%3E%3Cb%20style=x%3E".to_owned(),
        "/notes/new".to_owned(),
        format!("/notes/new?folder={tag}"),
        format!("/notes/{id}"),
        format!("/notes/{id}/edit"),
        format!("/notes/{id}/history"),
        format!("/notes/{id}/history/1"),
        "/folders".to_owned(),
        format!("/folders/{folder}"),
        "/trash".to_owned(),
        "/lists".to_owned(),
        format!("/lists/{list}"),
    ] {
        let page = site.page(&path, &site.owner).await;
        assert!(page.contains("&#60;script&#62;"), "{path}");
        assert_clean(&path, &page);
    }
    for path in ["/search?q=needle", "/search?q=%3Cb%20style=x%3E"] {
        let fragment = site.get_htmx(path, &site.owner, "").await;
        assert_clean(path, &text(fragment).await);
    }

    let fields = [
        ("title", HOSTILE),
        ("tags", HOSTILE),
        ("content", "</textarea><script>alert(1)</script>"),
        ("folder", HOSTILE),
    ];
    for (path, status) in [
        (format!("/notes/{id}/edit"), StatusCode::CONFLICT),
        ("/notes/x/edit".to_owned(), StatusCode::NOT_FOUND),
        ("/notes/new".to_owned(), StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let response = site.post(&path, &site.owner, &fields).await;
        assert_eq!(response.status(), status, "{path}");
        assert_clean(&path, &text(response).await);
    }
    let fields = [("name", HOSTILE), ("parent", "")];
    let taken = site.post("/folders", &site.owner, &fields).await;
    assert_eq!(taken.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_clean("/folders", &text(taken).await);
}

#[tokio::test]
async fn pages_for_visitors_are_clean() {
    let app = TestApp::without_users(&[]).await;
    assert_clean("/setup", &text(app.get("/setup", "").await).await);
    let fields = [
        ("token", "x"),
        ("name", HOSTILE),
        ("email", HOSTILE),
        ("password", "x"),
    ];
    assert_clean("/setup", &text(app.post("/setup", &fields).await).await);

    let app = TestApp::new().await;
    assert_clean("/login", &text(app.get("/login", "").await).await);
    assert_clean("/login", &text(app.login(HOSTILE, "x").await).await);
    let path = format!("/invite/{}", app.invite("ion@example.com").await);
    let fields = [("name", HOSTILE), ("password", "x")];
    assert_clean("/invite", &text(app.get(&path, "").await).await);
    assert_clean("/invite", &text(app.post(&path, &fields).await).await);
}

#[tokio::test]
async fn errors_are_pages_too() {
    let app = TestApp::new().await;
    for path in ["/no", "/invite/x", "/setup", "/%3Cscript%3E"] {
        let response = app.get(path, "").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        let page = text(response).await;
        assert!(page.contains("<h1") && page.contains("app.css"), "{path}");
        assert_clean(path, &page);
    }

    app.execute("DROP TABLE sessions").await;
    let broken = app.get("/", "mydrawers_session=x").await;
    assert_eq!(broken.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let page = text(broken).await;
    assert!(page.contains("Something went wrong") && !page.contains("sessions"));
    assert_clean("500", &page);
}

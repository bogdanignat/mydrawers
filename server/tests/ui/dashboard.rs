use axum::http::StatusCode;
use mydrawers::{
    actor::{Actor, ActorKind},
    notes::{model::Visibility, trash},
    tasks::{
        lists,
        model::{ListKind, ListUpdate},
    },
};

use crate::{
    common::{TestApp, location, text},
    drawers::{add, new_drawer, spec, titled},
    lists::content,
    site::Site,
};

/// The number on the drawer that leads to `href`, if the page has it.
fn count(page: &str, href: &str) -> Option<String> {
    let (_, card) = content(page).split_once(&format!("href=\"{href}\""))?;
    let (card, _) = card.split_once("</a>")?;
    let (_, count) = card.split_once("tabular-nums\">")?;
    Some(count.split_once('<')?.0.to_owned())
}

#[tokio::test]
async fn drawers_count_only_what_the_user_sees_there() {
    let site = Site::new().await;
    let (db, owner) = (site.family.db(), &site.family.owner);
    site.private().await;
    site.shared().await;
    let trashed = site.shared().await.info.id;
    trash::put(db, owner, &trashed).await.unwrap();

    let create = async |kind, visibility| {
        let list = lists::create(db, owner, "List", visibility, kind, Vec::new());
        list.await.unwrap()
    };
    create(ListKind::Todo, Visibility::Private).await;
    create(ListKind::Todo, Visibility::Shared).await;
    create(ListKind::Checklist, Visibility::Private).await;
    let old = create(ListKind::Todo, Visibility::Shared).await;
    let archive = ListUpdate {
        archived: Some(true),
        ..ListUpdate::default()
    };
    let archived = lists::update(db, owner, &old.id, old.version, archive).await;
    archived.unwrap();

    for (cookie, expected) in [
        (&site.owner, ["2", "2", "1"]),
        (&site.member, ["1", "1", "0"]),
    ] {
        let page = site.page("/", cookie).await;
        let counts = ["/notes", "/todos", "/lists"].map(|href| count(&page, href).unwrap());
        assert_eq!(counts, expected);
    }
}

#[tokio::test]
async fn old_addresses_of_the_notes_lead_to_the_new_ones() {
    let site = Site::new().await;
    for query in ["folder=x", "tag=a%26b+c", "shared=1", "tag=y&cursor=z"] {
        let response = site.get(&format!("/?{query}"), &site.owner).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{query}");
        assert_eq!(location(&response), format!("/notes?{query}"));
    }
    let page = site.page("/?utm=x", &site.owner).await;
    assert!(count(&page, "/notes").is_some());
}

#[tokio::test]
async fn without_notes_there_are_only_the_drawers_of_tasks() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "tasks")]).await;
    let session = app.session().await;
    for path in ["/", "/?folder=x"] {
        let response = app.get(path, &session).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let page = text(response).await;
        assert_eq!(count(&page, "/todos").as_deref(), Some("0"), "{path}");
        assert_eq!(count(&page, "/lists").as_deref(), Some("0"), "{path}");
        assert!(!page.contains("href=\"/notes\""), "{path}");
    }
}

#[tokio::test]
async fn drawers_of_the_family_have_their_accent_and_count() {
    let site = Site::new().await;
    let (db, owner) = (site.family.db(), &site.family.owner);
    let shared = new_drawer(db, owner, Visibility::Shared, spec("shelf", "rose")).await;
    let private = new_drawer(db, owner, Visibility::Private, spec("list", "sky")).await;
    for title in ["Ion", "Emma"] {
        add(db, owner, &shared.id, titled(title)).await;
    }
    let [shared, private] = [shared, private].map(|drawer| format!("/drawers/{}", drawer.id));

    let page = site.page("/", &site.owner).await;
    assert_eq!(count(&page, &shared).as_deref(), Some("2"));
    assert_eq!(count(&page, &private).as_deref(), Some("0"));
    assert!(page.contains("bg-drawer-rose") && page.contains("bg-drawer-sky"));
    assert!(!page.contains("style="));
    for cookie in [&site.member, &site.admin] {
        let page = site.page("/", cookie).await;
        assert_eq!(count(&page, &shared).as_deref(), Some("2"));
        assert!(!page.contains(&private) && !page.contains("bg-drawer-sky"));
    }
}

#[tokio::test]
async fn without_the_module_there_are_no_drawers_of_the_family() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "notes,tasks")]).await;
    let user = app.admin().0;
    let actor = Actor {
        kind: ActorKind::User,
        label: user.name.clone(),
        user,
    };
    let db = &app.state.db;
    let drawer = new_drawer(db, &actor, Visibility::Private, spec("shelf", "rose")).await;
    let session = app.session().await;
    let page = text(app.get("/", &session).await).await;
    assert!(count(&page, "/notes").is_some());
    assert!(!page.contains("/drawers/") && !page.contains("bg-drawer-rose"));
    let gone = app.get(&format!("/drawers/{}", drawer.id), &session).await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
}

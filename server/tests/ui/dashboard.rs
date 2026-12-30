use std::sync::Arc;

use axum::http::StatusCode;
use mydrawers::{
    config::Module,
    drawers::trash as drawer_trash,
    notes::{model::Visibility, trash},
    tasks::{
        lists,
        model::{ListKind, ListUpdate},
    },
};

use crate::{
    common::{
        TestApp,
        drawers::{add, new_drawer, share_with, titled},
        location,
    },
    drawers::spec,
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

    // Without notes, there is no new address.
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "tasks")]).await;
    let page = app.get("/?folder=x", &app.session().await).await;
    assert_eq!(page.status(), StatusCode::OK);
}

#[tokio::test]
async fn drawers_of_the_family_have_their_accent_and_count() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let shared = new_drawer(family, owner, Visibility::Shared, spec("shelf", "rose")).await;
    let private = new_drawer(family, owner, Visibility::Private, spec("list", "sky")).await;
    for title in ["Ion", "Emma"] {
        add(family, owner, &shared.id, titled(title)).await;
    }
    let db = family.db();
    let trashed = add(family, owner, &shared.id, titled("Persuasion")).await;
    drawer_trash::put_item(db, owner, &trashed.id)
        .await
        .unwrap();
    let gone = new_drawer(family, owner, Visibility::Shared, spec("list", "amber")).await;
    drawer_trash::put_drawer(db, owner, &gone.id).await.unwrap();
    let [shared, private] = [shared, private].map(|drawer| format!("/drawers/{}", drawer.id));

    let page = site.page("/", &site.owner).await;
    assert_eq!(count(&page, &shared).as_deref(), Some("2"));
    assert_eq!(count(&page, &private).as_deref(), Some("0"));
    assert!(page.contains("bg-drawer-rose") && page.contains("bg-drawer-sky"));
    assert!(!page.contains(&gone.id));
    for cookie in [&site.member, &site.admin] {
        let page = site.page("/", cookie).await;
        assert_eq!(count(&page, &shared).as_deref(), Some("2"));
        assert!(!page.contains(&private) && !page.contains("bg-drawer-sky"));
        assert!(!page.contains(&gone.id));
    }
}

#[tokio::test]
async fn a_drawer_with_chosen_members_has_the_icon_of_a_shared_one() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let drawer = new_drawer(family, owner, Visibility::Private, spec("list", "sky")).await;
    let shared_icon = "<circle cx=\"9\" cy=\"8\"";
    let before = site.page("/", &site.owner).await;
    assert!(!content(&before).contains(shared_icon));
    share_with(family, &drawer.id, &[&family.member]).await;
    for cookie in [&site.owner, &site.member] {
        let page = site.page("/", cookie).await;
        assert!(content(&page).contains(shared_icon));
    }
}

#[tokio::test]
async fn without_the_module_there_are_no_drawers_of_the_family() {
    let mut site = Site::new().await;
    let config = Arc::get_mut(&mut site.family.app.state.config).unwrap();
    config.modules = vec![Module::Notes, Module::Tasks];
    let (family, owner) = (&site.family, &site.family.owner);
    let drawer = new_drawer(family, owner, Visibility::Private, spec("shelf", "rose")).await;
    let page = site.page("/", &site.owner).await;
    assert!(count(&page, "/notes").is_some());
    assert!(!page.contains("/drawers/") && !page.contains("bg-drawer-rose"));
    let path = format!("/drawers/{}", drawer.id);
    let gone = site.get(&path, &site.owner).await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
}

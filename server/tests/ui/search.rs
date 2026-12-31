use std::sync::Arc;

use axum::http::StatusCode;
use mydrawers::{
    config::Module,
    drawers::model::Visibility::{Private, Shared},
};

use crate::{
    common::{
        drawers::{add, new_drawer, titled},
        text,
    },
    drawers::spec,
    lists::content,
    markup::{HOSTILE, assert_clean},
    site::Site,
};

const BAR: &str = "action=\"/search\"";

async fn site_with(modules: &[Module]) -> Site {
    let mut site = Site::new().await;
    let config = Arc::get_mut(&mut site.family.app.state.config).unwrap();
    config.modules = modules.to_vec();
    site
}

/// An item and a note of the owner about a forest. Returns the links to them.
async fn forest(site: &Site) -> [String; 2] {
    let (family, owner) = (&site.family, &site.family.owner);
    let drawer = new_drawer(family, owner, Private, spec("list", "slate")).await;
    let item = add(family, owner, &drawer.id, titled("Pădurea spânzuraților")).await;
    let note = family.note("Plimbare", "Prin pădure", Private);
    [
        format!("href=\"/drawers/{}/items/{}\"", drawer.id, item.id),
        format!("href=\"/notes/{}\"", note.await.info.id),
    ]
}

#[tokio::test]
async fn a_search_looks_in_every_module_that_is_on() {
    for (modules, shown) in [
        (vec![Module::Notes, Module::Drawers], [true, true]),
        (vec![Module::Drawers], [true, false]),
        (vec![Module::Notes], [false, true]),
        (vec![Module::Tasks], [false, false]),
    ] {
        let site = site_with(&modules).await;
        let links = forest(&site).await;
        let has_search = shown != [false, false];
        let home = site.page("/", &site.owner).await;
        assert_eq!(home.contains(BAR), has_search, "{modules:?}");
        for path in ["/search?q=padure", "/search?q=P%C4%82DURE"] {
            if !has_search {
                let response = site.get(path, &site.owner).await;
                assert_eq!(response.status(), StatusCode::NOT_FOUND);
                continue;
            }
            // Both are private.
            for (cookie, shown) in [(&site.owner, shown), (&site.member, [false, false])] {
                let page = site.page(path, cookie).await;
                let found = links.each_ref().map(|link| content(&page).contains(link));
                assert_eq!(found, shown, "{modules:?} {path}");
            }
        }
    }
}

#[tokio::test]
async fn a_query_that_one_module_refuses_has_no_results() {
    let site = site_with(&[Module::Notes, Module::Drawers]).await;
    // Too long only for drawers; the note has it.
    let long = "x".repeat(201);
    let note = site.family.note("Long", &long, Private).await;
    let link = format!("href=\"/notes/{}\"", note.info.id);
    let path = format!("/search?q={long}");
    for (response, status) in [
        (
            site.get(&path, &site.owner).await,
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        // HTMX shows only what comes with 200.
        (site.get_htmx(&path, &site.owner, "").await, StatusCode::OK),
    ] {
        assert_eq!(response.status(), status);
        let html = text(response).await;
        assert!(html.contains("at most 200 characters") && !html.contains(&link));
    }
}

#[tokio::test]
async fn hostile_names_are_shown_as_text() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let drawer = new_drawer(family, owner, Shared, spec("list", "slate")).await;
    add(family, owner, &drawer.id, titled(HOSTILE)).await;
    // Longer than the service accepts.
    let rename = sqlx::query("UPDATE drawers SET name = ?").bind(HOSTILE);
    rename.execute(family.db()).await.unwrap();
    let path = "/search?q=script";
    let page = site.page(path, &site.member).await;
    let fragment = text(site.get_htmx(path, &site.member, "").await).await;
    for html in [content(&page), &fragment] {
        // The title and the name of the drawer.
        assert_eq!(html.matches("&#60;script&#62;").count(), 2);
    }
    assert_clean(path, &page);
    assert_clean(path, &fragment);
}

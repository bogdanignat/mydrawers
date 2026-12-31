use std::sync::Arc;

use axum::http::StatusCode;
use mydrawers::{
    config::Module,
    drawers::{
        model::Visibility::{Private, Shared},
        trash,
    },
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
const HEADINGS: [&str; 2] = [">Drawers</h2>", ">Notes</h2>"];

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
    ] {
        let site = site_with(&modules).await;
        let links = forest(&site).await;
        assert!(site.page("/", &site.owner).await.contains(BAR));
        for query in ["padure", "P%C4%82DURE"] {
            let path = format!("/search?q={query}");
            let page = site.page(&path, &site.owner).await;
            let fragment = text(site.get_htmx(&path, &site.owner, "").await).await;
            for html in [content(&page), &fragment] {
                let found = links.each_ref().map(|link| html.contains(link));
                assert_eq!(found, shown, "{modules:?} {path}");
                // The drawer of the item.
                assert_eq!(html.contains(">Books<"), shown[0], "{modules:?}");
                // Notes have "edited by".
                assert_eq!(html.contains("edited <time"), shown[0], "{modules:?}");
                let has_headings = HEADINGS.map(|heading| html.contains(heading));
                assert_eq!(has_headings, [shown == [true, true]; 2], "{modules:?}");
                let summary = match shown {
                    [true, true] => "2 matches found.",
                    _ => "1 match found.",
                };
                assert!(html.contains(summary), "{modules:?}");
            }
        }
        for (path, summary) in [
            ("/search", "Type a few words to search."),
            ("/search?q=nothing", "No matches found for “nothing”."),
        ] {
            let page = site.page(path, &site.owner).await;
            assert!(content(&page).contains(summary), "{modules:?} {path}");
        }
    }
}

#[tokio::test]
async fn without_notes_and_drawers_there_is_no_search() {
    let site = site_with(&[Module::Tasks]).await;
    for path in ["/", "/todos", "/account"] {
        assert!(!site.page(path, &site.owner).await.contains(BAR), "{path}");
    }
    let response = site.get("/search?q=x", &site.owner).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_query_that_one_module_refuses_has_no_results() {
    // Too long only for drawers; the note has it.
    let long = "x".repeat(201);
    let path = format!("/search?q={long}");
    for (modules, status, limit) in [
        (vec![Module::Notes], StatusCode::OK, 500),
        (
            vec![Module::Notes, Module::Drawers],
            StatusCode::UNPROCESSABLE_ENTITY,
            200,
        ),
    ] {
        let site = site_with(&modules).await;
        let note = site.family.note("Long", &long, Private);
        let link = format!("href=\"/notes/{}\"", note.await.info.id);
        let refused = status != StatusCode::OK;
        let bar = format!("maxlength=\"{limit}\" placeholder=\"Search\"");
        assert!(site.page("/", &site.owner).await.contains(&bar));
        for (response, status) in [
            (site.get(&path, &site.owner).await, status),
            // HTMX shows only what comes with 200.
            (site.get_htmx(&path, &site.owner, "").await, StatusCode::OK),
        ] {
            assert_eq!(response.status(), status, "{modules:?}");
            let html = text(response).await;
            assert_eq!(html.contains(&link), !refused, "{modules:?}");
            assert_eq!(html.contains("at most 200 characters"), refused);
        }
    }
}

#[tokio::test]
async fn only_the_first_matches_are_shown() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let drawer = new_drawer(family, owner, Private, spec("list", "slate")).await;
    for number in 1..=51 {
        add(family, owner, &drawer.id, titled(&format!("Ion {number}"))).await;
    }
    let page = site.page("/search?q=ion", &site.owner).await;
    let html = content(&page);
    assert!(html.contains("The first 50 matches."));
    let link = format!("href=\"/drawers/{}/items/", drawer.id);
    assert_eq!(html.matches(&link).count(), 50);
}

#[tokio::test]
async fn items_of_others_and_in_the_trash_are_not_found() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let private = new_drawer(family, owner, Private, spec("list", "slate")).await;
    let shared = new_drawer(family, owner, Shared, spec("list", "slate")).await;
    add(family, owner, &private.id, titled("Ion private")).await;
    add(family, owner, &shared.id, titled("Ion shared")).await;
    let trashed = add(family, owner, &shared.id, titled("Ion trashed")).await;
    trash::put_items(family.db(), owner, &shared.id, &[trashed.id])
        .await
        .unwrap();
    for (cookie, expected) in [
        (&site.owner, [true, true, false]),
        (&site.member, [false, true, false]),
        (&site.admin, [false, true, false]),
    ] {
        let page = site.page("/search?q=ion", cookie).await;
        let titles = [">Ion private<", ">Ion shared<", ">Ion trashed<"];
        assert_eq!(titles.map(|title| page.contains(title)), expected);
    }
}

#[tokio::test]
async fn typing_adds_one_step_to_the_history() {
    let site = Site::new().await;
    let path = "/search?q=x";
    for (current, header) in [
        ("http://localhost:8080/", "hx-push-url"),
        ("http://localhost:8080/search?q=y", "hx-replace-url"),
    ] {
        let response = site.get_htmx(path, &site.owner, current).await;
        assert_eq!(response.headers()[header], path, "{current}");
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

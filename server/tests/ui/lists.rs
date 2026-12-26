use axum::http::{StatusCode, header};
use mydrawers::notes::{
    model::{NewNote, Visibility},
    service,
};

use crate::{
    common::{family::new_note, text},
    site::Site,
};

const HOME: &str = "http://localhost:8080/";
const SEARCH: &str = "http://localhost:8080/search?q=so";

fn titles(page: &str) -> Vec<&str> {
    let links = page
        .split("after:absolute after:inset-0\" href=\"/notes/")
        .skip(1);
    links
        .map(|link| link.split(['>', '<']).nth(1).unwrap())
        .collect()
}

#[tokio::test]
async fn long_lists_have_pages_that_keep_the_filter() {
    let site = Site::new().await;
    let family = &site.family;
    for number in 0..35 {
        let note = NewNote {
            tags: vec!["r&d".to_owned()],
            ..new_note(&format!("Note {number}"), "", Visibility::Private)
        };
        service::create(family.db(), &family.owner, note)
            .await
            .unwrap();
    }
    family.note("Other", "", Visibility::Private).await;

    let first = site.page("/?tag=r%26d", &site.owner).await;
    assert_eq!(titles(&first).len(), 30);
    assert!(first.contains("href=\"/?tag=r%26d\" aria-current=\"page\""));
    let older = first
        .split("href=\"")
        .find(|link| link.contains("cursor="))
        .unwrap();
    let older = older.split('"').next().unwrap().replace("&#38;", "&");
    assert!(older.starts_with("/?tag=r%26d&cursor="), "{older}");

    let second = site.page(&older, &site.owner).await;
    assert_eq!(titles(&second).len(), 5);
    assert!(!second.contains("cursor=") && second.contains("Newest notes"));
    let mut all = [titles(&first), titles(&second)].concat();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 35);

    let invalid = site.get("/?cursor=x", &site.owner).await;
    assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn lists_are_filtered() {
    let site = Site::new().await;
    site.shared().await;
    site.private().await;
    let all = site.page("/", &site.owner).await;
    assert_eq!(titles(&all).len(), 2);
    assert_eq!(
        titles(&site.page("/?shared=1", &site.owner).await),
        ["Recipe"]
    );
    assert_eq!(titles(&site.page("/", &site.member).await), ["Recipe"]);

    site.submit("/folders", &site.owner, &[("name", "Work"), ("parent", "")])
        .await;
    let folders = site.page("/folders", &site.owner).await;
    let folder = folders.split("href=\"/?folder=").nth(1).unwrap();
    let folder = folder.split('"').next().unwrap();
    let empty = site.page(&format!("/?folder={folder}"), &site.owner).await;
    assert!(titles(&empty).is_empty() && empty.contains("There are no notes here."));
}

#[tokio::test]
async fn search_highlights_the_words_that_were_found() {
    let site = Site::new().await;
    site.family
        .note("Lunch", "Tomato <soup> & bread", Visibility::Shared)
        .await;
    let page = site.page("/search?q=soup", &site.member).await;
    assert!(page.contains("Tomato &#60;<mark>soup</mark>&#62; &#38; bread"));
    assert!(page.contains("value=\"soup\"") && page.contains("1 note found."));
    let none = site.page("/search?q=%3Cq%3E", &site.member).await;
    assert!(none.contains("No notes found for “&#60;q&#62;”."));
    assert!(
        site.page("/search", &site.member)
            .await
            .contains("Type a few words")
    );

    let too_long = format!("/search?q={}", "a".repeat(501));
    let response = site.get(&too_long, &site.member).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(text(response).await.contains("at most 500 characters"));
}

#[tokio::test]
async fn htmx_gets_only_the_results() {
    let site = Site::new().await;
    site.shared().await;
    for (current, header, other) in [
        (HOME, "hx-push-url", "hx-replace-url"),
        (SEARCH, "hx-replace-url", "hx-push-url"),
        ("not a url", "hx-push-url", "hx-replace-url"),
    ] {
        let response = site.get_htmx("/search?q=soup", &site.owner, current).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header], "/search?q=soup");
        assert!(!response.headers().contains_key(other));
        assert_eq!(response.headers()[header::VARY], "HX-Request");
        let fragment = text(response).await;
        assert!(fragment.contains("<mark>Soup</mark>") && !fragment.contains("<html"));
        assert!(fragment.contains("id=\"search-status\" hx-swap-oob=\"innerHTML\""));
    }
    let full = site.get("/search?q=soup", &site.owner).await;
    assert_eq!(full.headers()[header::VARY], "HX-Request");
    let page = text(full).await;
    assert!(page.contains("<html") && page.contains("id=\"search-status\" aria-live=\"polite\""));
}

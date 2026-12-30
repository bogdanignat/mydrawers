//! The comments on the page of an item.

use axum::http::StatusCode;
use mydrawers::drawers::{
    comments,
    model::{
        Actor, Comment,
        Visibility::{Private, Shared},
    },
};

use crate::{
    common::{family::through_mcp, form_as, location, text},
    drawers::books,
    lists::content,
    markup::{HOSTILE, assert_clean},
    site::Site,
};

const COUNT: &str = "SELECT COUNT(*) FROM drawer_comments";

async fn say(site: &Site, actor: &Actor, drawer: &str, item: &str, text: &str) -> Comment {
    let added = comments::add(site.family.db(), actor, drawer, item, text).await;
    added.unwrap()
}

#[tokio::test]
async fn comments_are_added_and_deleted_on_the_page_of_the_item() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let path = format!("/drawers/{}/items/{}", drawer.id, item.id);
    let form = format!("{path}/comments");
    let page = site.page(&path, &site.member).await;
    assert!(page.contains("There are no comments."));
    assert!(page.contains(&format!("action=\"{form}#comments\"")));

    let back = format!("{path}#comments");
    let fields = [("text", "Line 1\r\nLine 2")];
    assert_eq!(site.submit(&form, &site.member, &fields).await, back);
    let app = Actor {
        label: "Helper".to_owned(),
        ..through_mcp(&site.family.owner)
    };
    let hostile = say(&site, &app, &drawer.id, &item.id, HOSTILE).await;
    let delete = format!("{form}/{}/delete", hostile.id);

    // The owner wrote one of them and has the drawer, the member wrote the other one.
    for (cookie, deletes) in [(&site.owner, 2), (&site.member, 1), (&site.admin, 0)] {
        let page = site.page(&path, cookie).await;
        assert_clean(&path, &page);
        let page = content(&page);
        for text in [
            ">Line 1\nLine 2</p>",
            "&#60;script&#62;",
            ">Ana</span> through Helper (AI app), <time",
            ">Ion</span>, <time",
        ] {
            assert!(page.contains(text), "{text}");
        }
        assert_eq!(page.matches("Delete comment").count(), deletes);
        let can_delete = page.contains(&format!("action=\"{delete}\""));
        assert_eq!(can_delete, cookie == &site.owner);
    }
    for cookie in [&site.member, &site.admin] {
        let refused = site.post(&delete, cookie, &[]).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    }
    assert_eq!(site.family.app.number(COUNT).await, 2);
    assert_eq!(site.submit(&delete, &site.owner, &[]).await, back);
    assert_eq!(site.family.app.number(COUNT).await, 1);
}

#[tokio::test]
async fn a_refused_comment_stays_in_the_form() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let path = format!("/drawers/{}/items/{}/comments", drawer.id, item.id);
    // Both are longer than most forms can be.
    for longest in ["ș".repeat(4000), "😀".repeat(4000)] {
        let fields = [("text", &*longest)];
        site.submit(&path, &site.member, &fields).await;
    }
    for too_long in ["ș".repeat(4001), HOSTILE.repeat(100)] {
        let fields = [("text", &*too_long)];
        let refused = site.post(&path, &site.member, &fields).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let page = text(refused).await;
        assert_clean(&path, &page);
        assert!(page.contains("between 1 and 4000 characters."));
        let (_, form) = page.split_once("<textarea").unwrap();
        let (kept, _) = form.split_once("</textarea>").unwrap();
        for part in ["ș", "alert(1)"] {
            let expected = too_long.matches(part).count();
            assert_eq!(kept.matches(part).count(), expected, "{part}");
        }
    }
    let far_too_long = "x".repeat(256 * 1024);
    let fields = [("text", &*far_too_long)];
    let refused = site.post(&path, &site.member, &fields).await;
    assert_eq!(refused.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(site.family.app.number(COUNT).await, 2);
}

#[tokio::test]
async fn an_item_with_many_comments_says_that_it_has_more() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let path = format!("/drawers/{}/items/{}", drawer.id, item.id);
    let owner = &site.family.owner;
    for number in 0..50 {
        let text = format!("Comment {number}.");
        say(&site, owner, &drawer.id, &item.id, &text).await;
    }
    let page = site.page(&path, &site.member).await;
    assert!(page.contains("Comment 0.") && !page.contains("Only the newest"));
    say(&site, owner, &drawer.id, &item.id, "Last").await;
    let page = site.page(&path, &site.member).await;
    assert!(page.contains("Only the newest 50 of 51 are shown."));
    assert!(page.contains("Comment 1.") && !page.contains("Comment 0."));
}

#[tokio::test]
async fn strangers_and_other_sites_change_no_comments() {
    let site = Site::new().await;
    let app = &site.family.app;
    let (drawer, item) = books(&site, Private, "shelf").await;
    let owner = &site.family.owner;
    let comment = say(&site, owner, &drawer.id, &item.id, "Mine").await;
    let add = format!("/drawers/{}/items/{}/comments", drawer.id, item.id);
    let fields = [("text", "x")];
    for path in [add.clone(), format!("{add}/{}/delete", comment.id)] {
        for cookie in ["", "mydrawers_session=x"] {
            let refused = site.post(&path, cookie, &fields).await;
            assert_eq!(refused.status(), StatusCode::SEE_OTHER, "{path}");
            assert!(location(&refused).starts_with("/login"), "{path}");
        }
        for cookie in [&site.member, &site.admin] {
            let refused = site.post(&path, cookie, &fields).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        }
        let mut unknown = form_as(&site.owner, &path, &fields);
        unknown.headers_mut().remove("sec-fetch-site");
        let mut foreign = form_as(&site.owner, &path, &fields);
        let cross_site = "cross-site".parse().unwrap();
        foreign.headers_mut().insert("sec-fetch-site", cross_site);
        for request in [unknown, foreign] {
            let refused = app.send(request).await;
            assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{path}");
        }
    }
    assert_eq!(app.number(COUNT).await, 1);
}

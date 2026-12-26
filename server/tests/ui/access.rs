use std::sync::Arc;

use axum::http::{StatusCode, header};
use mydrawers::notes::{folders, service, trash};

use crate::{
    common::{TestApp, form, location, text},
    site::{Site, note_forms, note_pages},
};

const UNKNOWN: &str = "0193f5a0-7c1e-7b52-8a4e-3f2d1c0b9a87";

#[tokio::test]
async fn anonymous_visitors_are_sent_to_sign_in() {
    let site = Site::new().await;
    let note = site.shared().await;
    let mut pages = note_pages(&note.info.id);
    for page in [
        "/",
        "/search?q=soup",
        "/notes/new",
        "/folders",
        "/folders/x",
        "/trash",
        "/export",
    ] {
        pages.push(page.to_owned());
    }
    for path in pages {
        let response = site.get(&path, "").await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        assert!(location(&response).starts_with("/login"), "{path}");
        assert!(text(response).await.is_empty());

        let response = site.get_htmx(&path, "", "http://localhost:8080/").await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT, "{path}");
        assert!(!response.headers().contains_key(header::LOCATION));
        let target = response.headers()["hx-redirect"].to_str().unwrap();
        assert!(target.starts_with("/login"), "{path}");
        assert!(text(response).await.is_empty());
    }

    let mut forms = note_forms(&note.info.id, "1");
    for path in [
        "/notes/new",
        "/folders",
        "/folders/x/rename",
        "/folders/x/move",
        "/folders/x/delete",
        "/trash/empty",
    ] {
        forms.push((path.to_owned(), Vec::new()));
    }
    for (path, fields) in forms {
        assert_eq!(site.submit(&path, "", &fields).await, "/login", "{path}");
    }
}

#[tokio::test]
async fn an_expired_search_comes_back_after_signing_in() {
    let site = Site::new().await;
    let response = site
        .get_htmx("/search?q=a%26b", "", "http://localhost:8080/")
        .await;
    let target = &response.headers()["hx-redirect"];
    assert_eq!(target, "/login?next=%2Fsearch%3Fq%3Da%2526b");
}

#[tokio::test]
async fn private_notes_of_others_do_not_exist() {
    let site = Site::new().await;
    let family = &site.family;
    let id = site.private().await.info.id;
    family.write(&family.owner, &id, "Secret 2").await.unwrap();
    // The pages exist, the earlier version included.
    for path in note_pages(&id) {
        site.page(&path, &site.owner).await;
    }
    for cookie in [&site.member, &site.admin] {
        for (path, unknown) in note_pages(&id).iter().zip(note_pages(UNKNOWN)) {
            let response = site.get(path, cookie).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            let page = text(response).await;
            assert_eq!(page, text(site.get(&unknown, cookie).await).await, "{path}");
        }
        let unknown = note_forms(UNKNOWN, "2");
        for ((path, fields), (unknown, _)) in note_forms(&id, "2").iter().zip(unknown) {
            let response = site.post(path, cookie, fields).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            let page = text(response).await;
            assert!(
                !page.contains("Diary") && !page.contains("Secret"),
                "{path}"
            );
            let expected = text(site.post(&unknown, cookie, fields).await).await;
            assert_eq!(page, expected, "{path}");
        }
        for path in ["/", "/search?q=secret", "/trash"] {
            assert!(!site.page(path, cookie).await.contains("Diary"), "{path}");
        }
    }
    let note = service::read(family.db(), &family.owner, &id)
        .await
        .unwrap();
    assert_eq!(
        (note.info.version, note.content_md.as_str()),
        (2, "Secret 2")
    );
}

#[tokio::test]
async fn a_note_in_the_trash_is_only_in_the_trash() {
    let site = Site::new().await;
    let id = site.private().await.info.id;
    let family = &site.family;
    trash::put(family.db(), &family.owner, &id).await.unwrap();
    for path in note_pages(&id) {
        let response = site.get(&path, &site.owner).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    assert!(site.page("/trash", &site.owner).await.contains("Diary"));
}

#[tokio::test]
async fn folders_of_others_do_not_exist() {
    let site = Site::new().await;
    let family = &site.family;
    let folder = folders::create(family.db(), &family.owner, None, "Taxes");
    let id = folder.await.unwrap().id;
    for cookie in [&site.member, &site.admin] {
        for path in [format!("/?folder={id}"), format!("/folders/{id}")] {
            let response = site.get(&path, cookie).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
        for (action, field) in [("rename", "name"), ("move", "parent"), ("delete", "x")] {
            let path = format!("/folders/{id}/{action}");
            let response = site.post(&path, cookie, &[(field, "")]).await;
            let refused = [StatusCode::NOT_FOUND, StatusCode::UNPROCESSABLE_ENTITY];
            assert!(refused.contains(&response.status()), "{path}");
            assert!(!text(response).await.contains("Taxes"), "{path}");
        }
        let fields = [("name", "x"), ("parent", id.as_str())];
        let response = site.post("/folders", cookie, &fields).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(!site.page("/folders", cookie).await.contains("Taxes"));
    }
    assert!(site.page("/folders", &site.owner).await.contains("Taxes"));
}

#[tokio::test]
async fn forms_of_other_sites_change_nothing() {
    let site = Site::new().await;
    let family = &site.family;
    let id = site.shared().await.info.id;
    family.write(&family.owner, &id, "Soup 2").await.unwrap();
    for (path, fields) in note_forms(&id, "2") {
        let mut request = form(&path, &fields);
        let headers = request.headers_mut();
        headers.insert(header::COOKIE, site.owner.parse().unwrap());
        headers.insert("sec-fetch-site", "cross-site".parse().unwrap());
        let response = site.family.app.send(request).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
    }
    let note = service::read(family.db(), &family.owner, &id)
        .await
        .unwrap();
    assert_eq!(note.info.version, 2);
}

#[tokio::test]
async fn without_the_module_there_are_no_notes_pages() {
    let mut app = TestApp::new().await;
    Arc::get_mut(&mut app.state.config).unwrap().modules.clear();
    let cookie = app.session().await;
    for path in ["/search?q=x", "/notes/new", "/folders", "/trash", "/export"] {
        let response = app.get(path, &cookie).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let home = text(app.get("/", &cookie).await).await;
    assert!(home.contains("Welcome") && home.contains("/logout"));
    assert!(!home.contains("/search") && !home.contains("/folders"));
}

use axum::http::StatusCode;
use mydrawers::notes::{
    model::Visibility::{Private, Shared},
    service,
};

use crate::{
    common::text,
    lists::{content, new_list},
    site::Site,
};

#[tokio::test]
async fn sharing_leads_to_what_the_user_still_sees() {
    let site = Site::new().await;
    let id = site.private().await.info.id;
    let path = format!("/notes/{id}");
    let share = format!("{path}/share");
    let unshare = format!("{path}/unshare");
    assert_eq!(site.submit(&share, &site.owner, &[]).await, path);
    assert!(site.page(&path, &site.member).await.contains("Secret"));
    assert_eq!(site.submit(&unshare, &site.owner, &[]).await, path);
    site.submit(&share, &site.owner, &[]).await;
    assert_eq!(site.submit(&unshare, &site.admin, &[]).await, "/");
    let hidden = site.get(&path, &site.admin).await;
    assert_eq!(hidden.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn notes_and_lists_say_the_same_about_who_sees_them() {
    let site = Site::new().await;
    let shared = site.shared().await.info.id;
    let private = site.private().await.info.id;
    let shared_list = new_list(&site, "Home", Shared).await.id;
    let private_list = new_list(&site, "Gifts", Private).await.id;
    let pill = async |path: String, cookie: &str, label: &str| {
        let page = site.page(&path, cookie).await;
        let (before, _) = content(&page).split_once(label).expect(&path);
        before[before.rfind("<span class=\"inline-flex").unwrap()..].to_owned()
    };
    for (note, list, cookie, label) in [
        (&shared, &shared_list, &site.owner, "Shared by you<"),
        (&shared, &shared_list, &site.member, "Shared by Ana<"),
        (&private, &private_list, &site.owner, "Private<"),
    ] {
        let expected = pill(format!("/lists/{list}"), cookie, label).await;
        assert!(expected.contains("<svg"), "{label}");
        for path in [
            format!("/notes/{note}"),
            "/".to_owned(),
            "/todos".to_owned(),
        ] {
            assert_eq!(pill(path, cookie, label).await, expected, "{label}");
        }
    }
}

#[tokio::test]
async fn the_menu_has_no_link_to_shared_notes() {
    let site = Site::new().await;
    let page = site.page("/", &site.owner).await;
    for link in ["href=\"/\"", "href=\"/todos\"", "href=\"/lists\""] {
        assert!(page.contains(link), "{link}");
    }
    assert!(!page.contains("/?shared=1"));
}

#[tokio::test]
async fn an_earlier_text_can_be_seen_and_restored() {
    let site = Site::new().await;
    let family = &site.family;
    let id = site.private().await.info.id;
    family.write(&family.owner, &id, "Changed").await.unwrap();
    let history = format!("/notes/{id}/history");
    assert!(
        site.page(&history, &site.owner)
            .await
            .contains("Version 1: Diary")
    );
    let old = format!("{history}/1");
    let page = site.page(&old, &site.owner).await;
    assert!(
        page.contains("<p>Secret</p>") && page.contains("name=\"expected_version\" value=\"2\"")
    );

    let restore = format!("{old}/restore");
    let stale = site.post(&restore, &site.owner, &[("expected_version", "1")]);
    let stale = stale.await;
    assert_eq!(stale.status(), StatusCode::CONFLICT);
    assert!(text(stale).await.contains("changed in the meantime"));
    let note = service::read(family.db(), &family.owner, &id)
        .await
        .unwrap();
    assert_eq!(note.content_md, "Changed");

    let target = site.submit(&restore, &site.owner, &[("expected_version", "2")]);
    assert_eq!(target.await, format!("/notes/{id}"));
    let note = service::read(family.db(), &family.owner, &id)
        .await
        .unwrap();
    assert_eq!(note.content_md, "Secret");
}

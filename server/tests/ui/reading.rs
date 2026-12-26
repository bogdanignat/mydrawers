use axum::http::StatusCode;
use mydrawers::notes::{model::Visibility, service, trash};

use crate::{
    common::{family::through_mcp, text},
    site::Site,
};

#[tokio::test]
async fn only_allowed_actions_have_buttons() {
    let site = Site::new().await;
    let family = &site.family;
    // Folders make the move form useful to everyone who could be allowed to use it.
    for cookie in [&site.owner, &site.member, &site.admin] {
        site.submit("/folders", cookie, &[("name", "Mine"), ("parent", "")])
            .await;
    }
    let shared = site.shared().await.info.id;
    let private = site.private().await.info.id;

    let all = ["share", "unshare", "move", "trash"];
    for (id, cookie, expected) in [
        (&private, &site.owner, &["share", "move", "trash"][..]),
        (&shared, &site.owner, &["unshare", "move", "trash"]),
        (&shared, &site.member, &[]),
        (&shared, &site.admin, &["unshare", "trash"]),
    ] {
        let page = site.page(&format!("/notes/{id}"), cookie).await;
        let shown = |action: &&str| page.contains(&format!("action=\"/notes/{id}/{action}\""));
        let actions: Vec<_> = all.into_iter().filter(shown).collect();
        assert_eq!(actions, expected);
        for link in ["edit", "history", "download"] {
            assert!(
                page.contains(&format!("href=\"/notes/{id}/{link}\"")),
                "{link}"
            );
        }
        for action in all {
            if !expected.contains(&action) && cookie != &site.owner {
                let path = format!("/notes/{id}/{action}");
                let response = site.post(&path, cookie, &[("folder", "")]).await;
                assert_eq!(response.status(), StatusCode::FORBIDDEN, "{action}");
            }
        }
    }

    trash::put(family.db(), &family.owner, &shared)
        .await
        .unwrap();
    for (cookie, restore, purge) in [
        (&site.owner, true, true),
        (&site.member, false, false),
        (&site.admin, true, false),
    ] {
        let page = site.page("/trash", cookie).await;
        assert_eq!(page.contains(&format!("/trash/{shared}/restore")), restore);
        assert_eq!(page.contains(&format!("/trash/{shared}/delete")), purge);
        assert_eq!(page.contains("/trash/empty"), purge);
    }
}

#[tokio::test]
async fn a_note_shows_its_owner_and_last_editor() {
    let site = Site::new().await;
    let family = &site.family;
    let id = site.shared().await.info.id;
    let path = format!("/notes/{id}");
    let assistant = through_mcp(&family.member);
    family.write(&assistant, &id, "**Hot** soup").await.unwrap();

    let page = site.page(&path, &site.member).await;
    assert!(page.contains("Shared by Ana") && page.contains("Assistant (AI app)"));
    assert!(page.contains("<strong>Hot</strong> soup"));
    assert!(
        site.page(&path, &site.owner)
            .await
            .contains("Shared by you")
    );
    let private = site.private().await.info.id;
    let page = site.page(&format!("/notes/{private}"), &site.owner).await;
    assert!(!page.contains("Shared by"));
}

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

    for path in [format!("{history}/99"), format!("{history}/x")] {
        let response = site.get(&path, &site.owner).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn history_from_before_sharing_is_only_for_the_owner() {
    let site = Site::new().await;
    let family = &site.family;
    let id = site.private().await.info.id;
    family.write(&family.owner, &id, "Public").await.unwrap();
    let share = service::set_visibility(family.db(), &family.owner, &id, Visibility::Shared);
    share.await.unwrap();
    let history = format!("/notes/{id}/history");
    assert!(
        site.page(&history, &site.member)
            .await
            .contains("There are no earlier versions.")
    );
    let old = site.get(&format!("{history}/1"), &site.member).await;
    assert_eq!(old.status(), StatusCode::NOT_FOUND);
    let restore = format!("{history}/1/restore");
    let restored = site.post(&restore, &site.member, &[("expected_version", "3")]);
    assert_eq!(restored.await.status(), StatusCode::NOT_FOUND);
}

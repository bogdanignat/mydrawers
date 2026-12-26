use axum::http::StatusCode;
use mydrawers::notes::{
    folders,
    model::{Actor, Note, NoteUpdate, Visibility},
    service, trash,
};

use crate::{
    common::text,
    site::{EDIT, Site},
};

async fn read(site: &Site, actor: &Actor, id: &str) -> Note {
    service::read(site.family.db(), actor, id).await.unwrap()
}

#[tokio::test]
async fn a_new_note_is_private_and_keeps_its_line_breaks() {
    let site = Site::new().await;
    let family = &site.family;
    let folder = folders::create(family.db(), &family.owner, None, "Work");
    let folder = folder.await.unwrap().id;
    let new = site
        .page(&format!("/notes/new?folder={folder}"), &site.owner)
        .await;
    assert!(new.contains(&format!(
        "<option value=\"{folder}\" selected>Work</option>"
    )));

    let fields = [
        ("title", "Plan"),
        ("tags", " Home, , work,home "),
        ("content", "\r\none\r\n\r\ntwo"),
        ("folder", folder.as_str()),
    ];
    let path = site.submit("/notes/new", &site.owner, &fields).await;
    let note = read(&site, &family.owner, path.strip_prefix("/notes/").unwrap()).await;
    assert_eq!(note.info.visibility, Visibility::Private);
    assert_eq!(note.info.folder_id.as_ref(), Some(&folder));
    assert_eq!(note.info.tags(), ["home", "work"]);
    assert_eq!(note.content_md, "\none\n\ntwo");
    // The parser drops only the first of the two.
    let page = site.page(&format!("{path}/edit"), &site.owner).await;
    assert!(page.contains(">\n\none\n\ntwo</textarea>"));
}

#[tokio::test]
async fn a_refused_note_keeps_what_was_typed_and_changes_nothing() {
    let site = Site::new().await;
    let id = site.private().await.info.id;
    let edit = format!("/notes/{id}/edit");
    for (title, tags, folder) in [
        ("", "a", ""),
        ("Kept title", &"b".repeat(51), ""),
        ("Kept title", &",".repeat(2001), ""),
        ("Kept title", "a, b", "missing"),
    ] {
        for path in ["/notes/new", &edit] {
            let fields = [
                ("title", title),
                ("tags", tags),
                ("content", "Typed text"),
                ("folder", folder),
                ("expected_version", "1"),
            ];
            let response = site.post(path, &site.owner, &fields).await;
            assert_eq!(
                response.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{path}"
            );
            let page = text(response).await;
            assert!(page.contains("role=\"alert\"") && page.contains("\nTyped text</textarea>"));
            assert!(page.contains(&format!("value=\"{title}\"")) && page.contains(tags));
        }
    }
    let note = read(&site, &site.family.owner, &id).await;
    assert_eq!((note.info.version, note.content_md.as_str()), (1, "Secret"));
    let notes = site.family.app.number("SELECT COUNT(*) FROM notes").await;
    assert_eq!(notes, 1);
}

#[tokio::test]
async fn a_conflict_shows_both_texts_and_can_be_settled() {
    let site = Site::new().await;
    let family = &site.family;
    let id = site.shared().await.info.id;
    let edit = format!("/notes/{id}/edit");
    assert!(
        site.page(&edit, &site.member)
            .await
            .contains("name=\"expected_version\" value=\"1\"")
    );
    family
        .write(&family.owner, &id, "Text of Ana")
        .await
        .unwrap();

    let mut fields = vec![
        ("title", "Title of Ion"),
        ("tags", "tag-of-ion"),
        ("content", "Text of Ion"),
        ("expected_version", "1"),
    ];
    let response = site.post(&edit, &site.member, &fields).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let page = text(response).await;
    for expected in [
        "\nText of Ion</textarea>",
        "\nText of Ana</textarea>",
        "value=\"Title of Ion\"",
        "value=\"tag-of-ion\"",
        "name=\"expected_version\" value=\"2\"",
    ] {
        assert!(page.contains(expected), "{expected}");
    }
    assert_eq!(
        read(&site, &family.owner, &id).await.content_md,
        "Text of Ana"
    );

    // A form without the version is never taken as up to date.
    fields.pop();
    let response = site.post(&edit, &site.member, &fields).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    fields.push(("expected_version", "2"));
    site.submit(&edit, &site.member, &fields).await;
    let note = read(&site, &family.owner, &id).await;
    assert_eq!(
        (note.info.title.as_str(), note.content_md.as_str()),
        ("Title of Ion", "Text of Ion")
    );
}

#[tokio::test]
async fn a_conflict_does_not_undo_a_move() {
    let site = Site::new().await;
    let family = &site.family;
    let id = site.shared().await.info.id;
    let edit = format!("/notes/{id}/edit");
    let new = async |name| {
        let folder = folders::create(family.db(), &family.owner, None, name).await;
        folder.unwrap().id
    };
    let (kitchen, garden) = (new("Kitchen").await, new("Garden").await);
    let page = site.page(&edit, &site.owner).await;
    assert!(page.contains("name=\"original_folder\" value=\"\""));
    let moved = service::move_to(family.db(), &family.owner, &id, Some(&kitchen));
    moved.await.unwrap();

    let send = async |cookie: &str, fields: &[(&str, &str)]| {
        let fields = [&EDIT[..], &[("expected_version", "1")], fields].concat();
        let response = site.post(&edit, cookie, &fields).await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        text(response).await
    };
    // The folder that the user left as it was follows the note; the one he chose stays.
    for (chosen, selected) in [("", &kitchen), (&garden, &garden)] {
        let page = send(&site.owner, &[("folder", chosen), ("original_folder", "")]).await;
        assert!(page.contains(&format!("<option value=\"{selected}\" selected>")));
        assert!(page.contains(&format!("name=\"original_folder\" value=\"{kitchen}\"")));
        assert!(page.contains("Folder: Kitchen</p>") && page.contains("Visibility: shared</p>"));
    }
    let unmoved = [("folder", kitchen.as_str()), ("original_folder", &kitchen)];
    let page = send(&site.owner, &unmoved).await;
    assert!(!page.contains("Folder: "));
    for fields in [&[][..], &[("folder", "")]] {
        let page = send(&site.member, fields).await;
        assert!(!page.contains("Folder: ") && !page.contains("Kitchen"));
        assert!(page.contains("Visibility: shared</p>"));
    }

    let mut fields = EDIT.to_vec();
    fields.extend([("expected_version", "2"), ("folder", kitchen.as_str())]);
    site.submit(&edit, &site.owner, &fields).await;
    let note = read(&site, &family.owner, &id).await;
    assert_eq!(note.info.folder_id, Some(kitchen));
}

#[tokio::test]
async fn searching_never_replaces_unsaved_text() {
    let site = Site::new().await;
    let id = site.private().await.info.id;
    let edit = format!("/notes/{id}/edit");
    let live = "hx-get=\"/search\"";
    assert!(site.page("/", &site.owner).await.contains(live));
    let mut pages = vec![
        site.page("/notes/new", &site.owner).await,
        site.page(&edit, &site.owner).await,
    ];
    for (version, status) in [
        ("0", StatusCode::CONFLICT),
        ("1", StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let fields = [
            ("title", "New"),
            ("tags", ""),
            ("content", "New"),
            ("folder", "missing"),
            ("expected_version", version),
        ];
        let response = site.post(&edit, &site.owner, &fields).await;
        assert_eq!(response.status(), status);
        pages.push(text(response).await);
    }
    for page in pages {
        assert!(page.contains("action=\"/search\"") && !page.contains(live));
    }
}

#[tokio::test]
async fn text_for_a_note_that_is_gone_can_become_a_new_note() {
    let site = Site::new().await;
    let family = &site.family;
    let id = site.shared().await.info.id;
    trash::put(family.db(), &family.owner, &id).await.unwrap();
    let fields = [
        ("title", "Mine"),
        ("tags", ""),
        ("content", "Long work"),
        ("expected_version", "1"),
    ];
    let response = site
        .post(&format!("/notes/{id}/edit"), &site.member, &fields)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let page = text(response).await;
    assert!(page.contains("\nLong work</textarea>") && page.contains("action=\"/notes/new\""));
    assert!(!page.contains(&id) && !page.contains("Recipe"));
}

#[tokio::test]
async fn folders_are_only_for_the_owner() {
    let site = Site::new().await;
    let family = &site.family;
    let folder = folders::create(family.db(), &family.owner, None, "Kitchen");
    let folder = folder.await.unwrap().id;
    let id = site.shared().await.info.id;
    let edit = format!("/notes/{id}/edit");
    let fields = |version| {
        let mut fields = EDIT.to_vec();
        fields.push(("expected_version", version));
        fields
    };

    let mut with_folder = fields("1");
    with_folder.push(("folder", &folder));
    site.submit(&edit, &site.owner, &with_folder).await;
    assert_eq!(
        read(&site, &family.owner, &id).await.info.folder_id,
        Some(folder.clone())
    );
    // A form without the field leaves the folder as it is.
    site.submit(&edit, &site.member, &fields("2")).await;
    assert_eq!(
        read(&site, &family.owner, &id).await.info.folder_id,
        Some(folder.clone())
    );

    assert!(
        site.page(&edit, &site.owner)
            .await
            .contains("name=\"folder\"")
    );
    for cookie in [&site.member, &site.admin] {
        for path in [format!("/notes/{id}"), edit.clone(), "/".to_owned()] {
            let page = site.page(&path, cookie).await;
            assert!(!page.contains("name=\"folder\""), "{path}");
            assert!(
                !page.contains(&folder) && !page.contains("Kitchen"),
                "{path}"
            );
        }
        let forged = [
            ("title", "Forged"),
            ("tags", ""),
            ("content", "Forged"),
            ("expected_version", "2"),
            ("folder", ""),
        ];
        let response = site.post(&edit, cookie, &forged).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    let note = read(&site, &family.owner, &id).await;
    assert_eq!(note.info.folder_id, Some(folder));
    assert_eq!((note.info.version, note.content_md.as_str()), (2, "New"));
}

#[tokio::test]
async fn the_longest_note_fits_in_the_form_and_more_is_refused() {
    let site = Site::new().await;
    let family = &site.family;
    let id = site.private().await.info.id;
    let edit = format!("/notes/{id}/edit");
    let send = async |lines: usize| {
        let content = "\r\n".repeat(lines);
        let fields = [
            ("title", "Lines"),
            ("tags", ""),
            ("content", content.as_str()),
            ("expected_version", "1"),
        ];
        site.post(&edit, &site.owner, &fields).await.status()
    };
    assert_eq!(send(400 * 1024).await, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(send(256 * 1024 + 1).await, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(send(256 * 1024).await, StatusCode::SEE_OTHER);
    let note = read(&site, &family.owner, &id).await;
    assert_eq!(note.content_md, "\n".repeat(256 * 1024));
    let unchanged = NoteUpdate::default();
    let same = service::update(family.db(), &family.owner, &id, 2, unchanged).await;
    assert_eq!(same.unwrap().info.version, 2);
}

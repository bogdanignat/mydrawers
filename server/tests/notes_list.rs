mod common;

use std::collections::HashSet;

use common::family::{Family, new_note};
use mydrawers::notes::{
    model::{Actor, Listed, NewNote, NoteFilter, Visibility::*},
    search::search,
    service, trash,
};

#[tokio::test]
async fn tags_and_lists_count_only_visible_active_notes() {
    let family = Family::new().await;
    let db = family.db();
    for (title, visibility, tag) in [
        ("Private", Private, "diagnosis"),
        ("Shared", Shared, "home"),
        ("Trashed", Shared, "home"),
    ] {
        let note = NewNote {
            tags: vec![tag.to_owned()],
            ..new_note(title, "text", visibility)
        };
        let note = service::create(db, &family.owner, note).await.unwrap();
        if title == "Trashed" {
            trash::put(db, &family.owner, &note.info.id).await.unwrap();
        }
    }
    let tags = async |actor: &Actor| {
        let tags = service::tags(db, actor).await.unwrap();
        let tags = tags.into_iter().map(|count| (count.tag, count.notes));
        tags.collect::<Vec<_>>()
    };
    let home = ("home".to_owned(), 1);
    let all = [("diagnosis".to_owned(), 1), home.clone()];
    assert_eq!(tags(&family.owner).await, all);
    assert_eq!(tags(&family.member).await, std::slice::from_ref(&home));
    assert_eq!(tags(&family.admin).await, [home]);

    for (actor, listed, expected) in [
        (&family.owner, Listed::Mine, 2),
        (&family.owner, Listed::Shared, 1),
        (&family.owner, Listed::All, 2),
        (&family.member, Listed::Mine, 0),
        (&family.member, Listed::Shared, 1),
        (&family.member, Listed::All, 1),
    ] {
        let filter = NoteFilter {
            listed,
            ..NoteFilter::default()
        };
        let page = service::list(db, actor, filter, None, 10).await.unwrap();
        assert_eq!(page.notes.len(), expected, "{} {listed:?}", actor.label);
    }
}

#[tokio::test]
async fn pages_contain_every_note_once() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    for number in 0..25 {
        // The last two are on no page.
        for tags in [vec!["All".to_owned()], vec!["Other".to_owned()], vec![]] {
            let note = NewNote {
                tags,
                ..new_note(&number.to_string(), "text", Private)
            };
            service::create(db, owner, note).await.unwrap();
        }
    }
    // Pages end between notes changed in the same second.
    family
        .app
        .execute("UPDATE notes SET updated_at = 1000 + seq / 10")
        .await;

    let mut seen = Vec::new();
    let mut cursor = None;
    loop {
        let filter = NoteFilter {
            tag: Some("ALL".to_owned()),
            ..NoteFilter::default()
        };
        let page = service::list(db, owner, filter, cursor.as_ref(), 5)
            .await
            .unwrap();
        assert_eq!(page.notes.len(), 5);
        assert!(page.notes.iter().all(|note| note.tags() == ["all"]));
        seen.extend(
            page.notes
                .into_iter()
                .map(|note| (note.updated_at, note.id)),
        );
        // A new note does not move the ones on the next pages.
        family.note("New", "text", Private).await;
        // As a client sends it back.
        cursor = page.next.map(|next| next.to_string().parse().unwrap());
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen.len(), 25);
    assert!(seen.is_sorted_by(|newer, older| newer > older));
    assert_eq!(seen.iter().collect::<HashSet<_>>().len(), 25);

    let all = service::list(db, owner, NoteFilter::default(), None, 0)
        .await
        .unwrap();
    assert_eq!(all.notes.len(), 1);
}

#[tokio::test]
async fn a_page_has_at_most_a_hundred_notes() {
    let family = Family::new().await;
    for _ in 0..101 {
        family.note("Note", "word", Private).await;
    }
    let (db, owner) = (family.db(), &family.owner);
    let page = service::list(db, owner, NoteFilter::default(), None, u32::MAX).await;
    let page = page.unwrap();
    assert_eq!(page.notes.len(), 100);
    assert!(page.next.is_some());
    assert_eq!(
        search(db, owner, "word", u32::MAX).await.unwrap().len(),
        100
    );
}

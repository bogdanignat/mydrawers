mod common;

use std::io::{Cursor, Read};

use common::family::{Family, new_note, outcome};
use mydrawers::notes::{
    export, folders,
    model::{Actor, NewNote, Visibility::*},
    service, trash,
};
use zip::ZipArchive;

/// The paths in the archive with their contents, sorted.
async fn exported(family: &Family, actor: &Actor) -> Vec<(String, String)> {
    let bytes = export::all(family.db(), actor).await.unwrap();
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut files = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        // `None` if extracting it could write outside the target directory.
        assert!(file.enclosed_name().is_some());
        let path = file.name().unwrap().into_owned();
        let mut content = String::new();
        file.read_to_string(&mut content).unwrap();
        files.push((path, content));
    }
    files.sort();
    files
}

fn files(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let files = expected.iter();
    files
        .map(|(path, content)| (path.to_string(), content.to_string()))
        .collect()
}

#[tokio::test]
async fn a_note_is_exported_with_its_exact_content() {
    let family = Family::new().await;
    let content = "# Título\r\n\n  text \n";
    let id = family.note("a/b: ../c", content, Private).await.info.id;
    let file = export::note(family.db(), &family.owner, &id).await.unwrap();
    assert_eq!(file.file_name, "a-b- .-c.md");
    assert_eq!(file.content_md, content);
}

#[tokio::test]
async fn the_archive_has_own_folders_and_the_shared_notes_of_others() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let work = folders::create(db, owner, None, "Work").await.unwrap().id;
    let plans = folders::create(db, owner, Some(&work), "../Plans").await;
    let plans = plans.unwrap().id;
    folders::create(db, owner, None, "shared").await.unwrap();
    for (folder_id, title, content, visibility) in [
        (Some(&plans), "Note", "1", Shared),
        (Some(&plans), "NOTE", "2", Private),
        (Some(&work), "CON", "3", Private),
        (None, "../../x", "4", Private),
    ] {
        let note = NewNote {
            folder_id: folder_id.cloned(),
            ..new_note(title, content, visibility)
        };
        service::create(db, owner, note).await.unwrap();
    }
    for (title, visibility) in [("Theirs", Shared), ("Secret", Private), ("Gone", Shared)] {
        let note = service::create(db, member, new_note(title, "5", visibility)).await;
        if title == "Gone" {
            trash::put(db, member, &note.unwrap().info.id)
                .await
                .unwrap();
        }
    }

    let expected = files(&[
        ("-.-x.md", "4"),
        ("Shared/Theirs.md", "5"),
        ("Work/", ""),
        ("Work/-Plans/", ""),
        ("Work/-Plans/NOTE (2).md", "2"),
        ("Work/-Plans/Note.md", "1"),
        ("Work/_CON.md", "3"),
        ("shared (2)/", ""),
    ]);
    assert_eq!(exported(&family, owner).await, expected);
    // The folder of a shared note is not revealed.
    let expected = files(&[
        ("Secret.md", "5"),
        ("Shared/Note.md", "1"),
        ("Theirs.md", "5"),
    ]);
    assert_eq!(exported(&family, member).await, expected);
}

#[tokio::test]
async fn an_archive_over_the_limit_is_refused() {
    let family = Family::new().await;
    family.note("Note", "", Private).await;
    // 257 notes of 256 KB, one more than the limit; written directly because it is much faster.
    family
        .app
        .execute(
            "WITH RECURSIVE numbers (number) AS
                 (SELECT 1 UNION ALL SELECT number + 1 FROM numbers WHERE number < 257)
             INSERT INTO notes (id, owner_id, title, content_md, visibility, version,
                 last_actor_type, last_actor_id, last_actor_label, created_at, updated_at)
             SELECT number, owner_id, 'Big', printf('%.*c', 256 * 1024, 'x'), 'private', 1,
                 'user', owner_id, 'Ana', 0, 0
             FROM numbers, notes",
        )
        .await;
    let export = export::all(family.db(), &family.owner).await;
    assert_eq!(outcome(export), "invalid");
    // Nobody else is affected.
    export::all(family.db(), &family.member).await.unwrap();

    family
        .app
        .execute("DELETE FROM notes WHERE id = '257'")
        .await;
    export::all(family.db(), &family.owner).await.unwrap();
}

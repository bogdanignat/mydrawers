mod common;

use common::family::{Family, new_note, outcome};
use mydrawers::{
    notes::{
        Error, Result, export, folders,
        model::{
            Actor, ContentUpdate, NewNote, NoteFilter, NoteInfo, NoteUpdate,
            Visibility::{self, Private, Shared},
        },
        revisions, search, service, trash,
    },
    repo::{members, users::Role},
};

const OK: &str = "ok";
const NO: &str = "forbidden";
const NONE: &str = "not found";
const BAD: &str = "invalid";

/// The owner on a shared and a private note, then the member and the admin on a shared note, then
/// both of them on a private note.
type Row = (&'static str, [&'static str; 6]);

const ACTIVE: &[Row] = &[
    ("read", [OK, OK, OK, OK, NONE, NONE]),
    ("list", [OK, OK, OK, OK, NONE, NONE]),
    ("search", [OK, OK, OK, OK, NONE, NONE]),
    ("title", [OK, OK, OK, OK, NONE, NONE]),
    ("content", [OK, OK, OK, OK, NONE, NONE]),
    ("tags", [OK, OK, OK, OK, NONE, NONE]),
    ("append", [OK, OK, OK, OK, NONE, NONE]),
    ("move", [OK, OK, NO, NO, NONE, NONE]),
    ("share", [OK, OK, NO, NO, NONE, NONE]),
    ("unshare", [OK, OK, NO, OK, NONE, NONE]),
    ("trash", [OK, OK, NO, OK, NONE, NONE]),
    ("restore", [BAD, BAD, NO, BAD, NONE, NONE]),
    ("purge", [BAD, BAD, NO, NO, NONE, NONE]),
    ("list trash", [NONE, NONE, NONE, NONE, NONE, NONE]),
    ("list revisions", [OK, OK, OK, OK, NONE, NONE]),
    ("read revision", [OK, OK, OK, OK, NONE, NONE]),
    ("restore revision", [OK, OK, OK, OK, NONE, NONE]),
    ("export", [OK, OK, OK, OK, NONE, NONE]),
];

const TRASHED: &[Row] = &[
    ("read", [NONE; 6]),
    ("list", [NONE; 6]),
    ("search", [NONE; 6]),
    ("title", [NONE; 6]),
    ("content", [NONE; 6]),
    ("tags", [NONE; 6]),
    ("append", [NONE; 6]),
    ("move", [NONE; 6]),
    ("share", [NONE; 6]),
    ("unshare", [NONE; 6]),
    ("trash", [NONE; 6]),
    ("restore", [OK, OK, NONE, OK, NONE, NONE]),
    ("purge", [OK, OK, NONE, NO, NONE, NONE]),
    ("list trash", [OK, OK, NONE, OK, NONE, NONE]),
    ("list revisions", [NONE; 6]),
    ("read revision", [NONE; 6]),
    ("restore revision", [NONE; 6]),
    ("export", [NONE; 6]),
];

/// Lists do not fail: a note that is missing from them counts as not found.
fn listed<'a>(mut notes: impl Iterator<Item = &'a NoteInfo>, id: &str) -> Result<()> {
    let found = notes.any(|note| note.id == id);
    found.then_some(()).ok_or(Error::NotFound)
}

async fn attempt(family: &Family, actor: &Actor, operation: &str, id: &str) -> Result<()> {
    let db = family.db();
    let version = state(family, id).await.0;
    let update = |update| service::update(db, actor, id, version, update);
    match operation {
        "read" => service::read(db, actor, id).await.map(drop),
        "list" => {
            let page = service::list(db, actor, NoteFilter::default(), None, 100).await?;
            listed(page.notes.iter(), id)
        }
        "search" => {
            let hits = search::search(db, actor, "current", 100).await?;
            listed(hits.iter().map(|hit| &hit.note), id)
        }
        "title" => {
            let title = Some("New".to_owned());
            let title = NoteUpdate {
                title,
                ..NoteUpdate::default()
            };
            update(title).await.map(drop)
        }
        "content" => {
            let content = ContentUpdate::Replace {
                old_text: "current".to_owned(),
                new_text: "new".to_owned(),
            };
            let content = NoteUpdate {
                content: Some(content),
                ..NoteUpdate::default()
            };
            update(content).await.map(drop)
        }
        "tags" => {
            let tags = NoteUpdate {
                tags: Some(vec!["new".to_owned()]),
                ..NoteUpdate::default()
            };
            update(tags).await.map(drop)
        }
        "append" => service::append(db, actor, id, "more").await.map(drop),
        "move" => service::move_to(db, actor, id, None).await.map(drop),
        "share" => service::set_visibility(db, actor, id, Shared).await,
        "unshare" => service::set_visibility(db, actor, id, Private).await,
        "trash" => trash::put(db, actor, id).await,
        "restore" => trash::restore(db, actor, id).await.map(drop),
        "purge" => trash::purge(db, actor, id).await,
        "list trash" => listed(trash::list(db, actor).await?.iter(), id),
        "list revisions" => revisions::list(db, actor, id).await.map(drop),
        "read revision" => revisions::read(db, actor, id, 1).await.map(drop),
        "restore revision" => revisions::restore(db, actor, id, 1, version)
            .await
            .map(drop),
        "export" => export::note(db, actor, id).await.map(drop),
        _ => unreachable!("{operation}"),
    }
}

/// The version, and everything else that an operation could change.
async fn state(family: &Family, id: &str) -> (i64, String) {
    let sql = "SELECT version, concat_ws('|', title, content_md, visibility, folder_id, deleted_at)
        FROM notes WHERE id = ?";
    let query = sqlx::query_as(sql).bind(id);
    query.fetch_one(family.db()).await.unwrap()
}

async fn check_matrix(rows: &[Row], in_trash: bool) {
    let family = Family::new().await;
    let (owner, member, admin) = (&family.owner, &family.member, &family.admin);
    let columns = [
        (owner, Shared),
        (owner, Private),
        (member, Shared),
        (admin, Shared),
        (member, Private),
        (admin, Private),
    ];
    for (operation, expected) in rows {
        for ((actor, visibility), expected) in columns.iter().zip(expected) {
            let id = family.note("Note", "old", *visibility).await.info.id;
            family.write(owner, &id, "current").await.unwrap();
            if in_trash {
                trash::put(family.db(), owner, &id).await.unwrap();
            }
            let before = state(&family, &id).await;

            let cell = format!("{operation}: {} on a {visibility:?} note", actor.label);
            let result = attempt(&family, actor, operation, &id).await;
            assert_eq!(outcome(result), *expected, "{cell}");
            if *expected != OK {
                assert_eq!(state(&family, &id).await, before, "{cell}");
            }
        }
    }
}

#[tokio::test]
async fn every_operation_on_an_active_note_follows_the_access_rules() {
    check_matrix(ACTIVE, false).await;
}

#[tokio::test]
async fn a_note_in_the_trash_can_only_be_restored_or_purged() {
    check_matrix(TRASHED, true).await;
}

#[tokio::test]
async fn only_the_owner_learns_the_folder_of_a_shared_note() {
    let family = Family::new().await;
    let db = family.db();
    let folder = folders::create(db, &family.owner, None, "Secret plans").await;
    let folder_id = Some(folder.unwrap().id);
    let note = NewNote {
        folder_id: folder_id.clone(),
        ..new_note("Note", "text", Shared)
    };
    let note = service::create(db, &family.owner, note).await.unwrap();
    assert_eq!(note.info.folder_id, folder_id);
    let id = note.info.id;

    let filter = || NoteFilter {
        folder_id: folder_id.clone(),
        ..NoteFilter::default()
    };
    let page = service::list(db, &family.owner, filter(), None, 10).await;
    assert_eq!(page.unwrap().notes[0].folder_id, folder_id);

    for actor in [&family.member, &family.admin] {
        let read = service::read(db, actor, &id).await.unwrap();
        assert_eq!(read.info.folder_id, None);
        let changed = service::append(db, actor, &id, "more").await.unwrap();
        assert_eq!(changed.info.folder_id, None);
        let page = service::list(db, actor, NoteFilter::default(), None, 10).await;
        assert_eq!(page.unwrap().notes[0].folder_id, None);
        let hits = search::search(db, actor, "text", 10).await.unwrap();
        assert_eq!(hits[0].note.folder_id, None);

        let page = service::list(db, actor, filter(), None, 10).await.unwrap();
        assert!(page.notes.is_empty());
    }
    trash::put(db, &family.owner, &id).await.unwrap();
    let trashed = trash::list(db, &family.admin).await.unwrap();
    assert_eq!(trashed[0].folder_id, None);
}

#[tokio::test]
async fn nobody_can_put_a_note_in_the_folder_of_someone_else() {
    let family = Family::new().await;
    let db = family.db();
    let folder = folders::create(db, &family.member, None, "Work").await;
    let folder_id = folder.unwrap().id;

    let note = family.note("Note", "text", Private).await;
    let moved = service::move_to(db, &family.owner, &note.info.id, Some(&folder_id)).await;
    assert_eq!(outcome(moved), NONE);
    let note = NewNote {
        folder_id: Some(folder_id),
        ..new_note("Note", "text", Private)
    };
    assert_eq!(
        outcome(service::create(db, &family.owner, note).await),
        NONE
    );
    // Not even by a query that forgets to check.
    let forced = sqlx::query("UPDATE notes SET folder_id = (SELECT id FROM folders)");
    assert!(forced.execute(db).await.is_err());
}

/// The versions of the revisions that `actor` can list.
async fn versions(family: &Family, actor: &Actor, id: &str) -> Vec<i64> {
    let revisions = revisions::list(family.db(), actor, id).await.unwrap();
    revisions.iter().map(|revision| revision.version).collect()
}

/// Makes the next change start a new revision.
async fn after_a_while(family: &Family) {
    let sql = "UPDATE note_revisions SET created_at = created_at - 601";
    family.app.execute(sql).await;
}

#[tokio::test]
async fn texts_from_before_sharing_stay_with_the_owner() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let set = async |visibility: Visibility, id: &str| {
        let set = service::set_visibility(db, owner, id, visibility).await;
        set.unwrap();
    };
    let id = family.note("Note", "secret 1", Private).await.info.id;
    family.write(owner, &id, "public 2").await.unwrap();
    set(Shared, &id).await; // version 3
    assert!(versions(&family, member, &id).await.is_empty());
    after_a_while(&family).await;
    family.write(owner, &id, "public 4").await.unwrap();
    assert_eq!(versions(&family, member, &id).await, [3]);

    set(Private, &id).await; // version 5
    after_a_while(&family).await;
    family.write(owner, &id, "secret 6").await.unwrap();
    after_a_while(&family).await;
    family.write(owner, &id, "public 7").await.unwrap();
    set(Shared, &id).await; // version 8
    family.write(member, &id, "public 9").await.unwrap();

    assert_eq!(versions(&family, owner, &id).await, [8, 6, 5, 3, 1]);
    for actor in [member, &family.admin] {
        assert_eq!(versions(&family, actor, &id).await, [8]);
        for hidden in [1, 3, 5, 6] {
            let read = revisions::read(db, actor, &id, hidden).await;
            assert_eq!(outcome(read), NONE, "version {hidden}");
            // Also with a wrong expected version, which would be a conflict.
            for expected in [9, 1] {
                let restored = revisions::restore(db, actor, &id, hidden, expected).await;
                assert_eq!(outcome(restored), NONE, "version {hidden}");
            }
        }
        let read = revisions::read(db, actor, &id, 8).await.unwrap();
        assert_eq!((&*read.title, &*read.content_md), ("Note", "public 7"));
    }
    let restored = revisions::restore(db, member, &id, 8, 9).await.unwrap();
    assert_eq!(restored.content_md, "public 7");
    let restored = revisions::restore(db, owner, &id, 1, 10).await.unwrap();
    assert_eq!(restored.content_md, "secret 1");
}

#[tokio::test]
async fn a_version_conflict_is_not_revealed_for_an_invisible_note() {
    let family = Family::new().await;
    let id = family.note("Note", "text", Private).await.info.id;
    for actor in [&family.member, &family.admin] {
        let update = NoteUpdate::default();
        let updated = service::update(family.db(), actor, &id, 99, update).await;
        assert_eq!(outcome(updated), NONE);
        let restored = revisions::restore(family.db(), actor, &id, 1, 99).await;
        assert_eq!(outcome(restored), NONE);
    }
}

#[tokio::test]
async fn rights_are_those_of_the_moment_of_the_change() {
    let family = Family::new().await;
    let (db, owner, admin) = (family.db(), &family.owner, &family.admin);
    let id = family.note("Note", "old", Shared).await.info.id;
    family.write(owner, &id, "current").await.unwrap();
    let deleted = family.note("Deleted", "text", Shared).await.info.id;
    trash::put(db, owner, &deleted).await.unwrap();
    let folder = folders::create(db, owner, None, "Work").await.unwrap().id;
    let before = (state(&family, &id).await, state(&family, &deleted).await);

    // Both of them were let in before this.
    let demoted = members::set_role(db, &admin.user.id, Role::Member).await;
    assert!(demoted.unwrap());
    assert!(members::disable(db, &owner.user.id).await.unwrap());
    for operation in ["unshare", "trash"] {
        let refused = attempt(&family, admin, operation, &id).await;
        assert_eq!(outcome(refused), NO, "{operation}");
    }
    assert_eq!(outcome(trash::restore(db, admin, &deleted).await), NONE);

    for operation in [
        "title",
        "content",
        "tags",
        "append",
        "move",
        "share",
        "unshare",
        "trash",
        "restore revision",
    ] {
        let refused = attempt(&family, owner, operation, &id).await;
        assert_eq!(outcome(refused), NO, "{operation}");
    }
    for operation in ["restore", "purge"] {
        let refused = attempt(&family, owner, operation, &deleted).await;
        assert_eq!(outcome(refused), NO, "{operation}");
    }
    assert_eq!(outcome(trash::empty(db, owner).await), NO);
    let new = new_note("New", "text", Private);
    assert_eq!(outcome(service::create(db, owner, new).await), NO);
    for refused in [
        folders::create(db, owner, None, "New").await.map(drop),
        folders::rename(db, owner, &folder, "New").await.map(drop),
        folders::move_to(db, owner, &folder, None).await.map(drop),
        folders::delete(db, owner, &folder).await,
    ] {
        assert_eq!(outcome(refused), NO);
    }
    let after = (state(&family, &id).await, state(&family, &deleted).await);
    assert_eq!(after, before);
    let folders = folders::list(db, owner).await.unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].name, "Work");
}

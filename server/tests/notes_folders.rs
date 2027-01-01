mod common;

use common::family::{Family, new_note, outcome};
use mydrawers::notes::{
    folders,
    model::{
        NewNote, NoteFilter,
        Visibility::{Private, Shared},
    },
    service, trash,
};

impl Family {
    async fn folder(&self, parent_id: Option<&str>, name: &str) -> String {
        let folder = folders::create(self.db(), &self.owner, parent_id, name).await;
        folder.unwrap().id
    }

    /// Folders inside one another; the first is at the top level.
    async fn chain(&self, name: &str, length: usize) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for _ in 0..length {
            let id = self.folder(ids.last().map(String::as_str), name).await;
            ids.push(id);
        }
        ids
    }
}

#[tokio::test]
async fn only_the_active_notes_of_the_owner_are_counted() {
    let family = Family::new().await;
    let db = family.db();
    let chain = family.chain("Folder", 2).await;
    let create = async |actor, folder: &str, visibility| {
        let note = NewNote {
            folder_id: Some(folder.to_owned()),
            ..new_note("Note", "text", visibility)
        };
        service::create(db, actor, note).await.unwrap().info.id
    };
    create(&family.owner, &chain[0], Private).await;
    create(&family.owner, &chain[0], Shared).await;
    let trashed = create(&family.owner, &chain[0], Private).await;
    trash::put(db, &family.owner, &trashed).await.unwrap();
    let inner = create(&family.owner, &chain[1], Private).await;
    family.note("Loose", "text", Private).await;
    let own = folders::create(db, &family.member, None, "Folder").await;
    let own = own.unwrap().id;
    create(&family.member, &own, Shared).await;

    let counts = folders::note_counts(db, &family.owner).await.unwrap();
    let expected = [(chain[0].clone(), 2), (chain[1].clone(), 1)];
    assert_eq!(counts, expected.into());
    let counts = folders::note_counts(db, &family.member).await.unwrap();
    assert_eq!(counts, [(own, 1)].into());
    let counts = folders::note_counts(db, &family.admin).await.unwrap();
    assert!(counts.is_empty());

    trash::put(db, &family.owner, &inner).await.unwrap();
    let counts = folders::note_counts(db, &family.owner).await.unwrap();
    assert_eq!(counts.get(&chain[1]), None);
}

#[tokio::test]
async fn names_are_unique_in_their_parent() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let work = family.folder(None, " Școală ").await;
    for same in ["Școală", "ȘCOALĂ", "s\u{326}coala\u{306}"] {
        let created = folders::create(db, owner, None, same).await;
        assert_eq!(outcome(created), "invalid", "{same}");
    }
    let inner = family.folder(Some(&work), "Școală").await;
    let moved = folders::move_to(db, owner, &inner, None).await;
    assert_eq!(outcome(moved), "invalid");
    let other = family.folder(None, "Other").await;
    let renamed = folders::rename(db, owner, &other, "școală").await;
    assert_eq!(outcome(renamed), "invalid");
    // The case of its own name can change.
    let renamed = folders::rename(db, owner, &work, "ȘCOALĂ").await.unwrap();
    assert_eq!(renamed.name, "ȘCOALĂ");
    // Someone else can use the same name.
    folders::create(db, &family.member, None, "Școală")
        .await
        .unwrap();

    let long = "a".repeat(101);
    for name in ["", " ", "a\nb", &long] {
        let created = folders::create(db, owner, None, name).await;
        assert_eq!(outcome(created), "invalid", "{name:?}");
    }
}

#[tokio::test]
async fn folders_of_others_do_not_exist() {
    let family = Family::new().await;
    let db = family.db();
    let id = family.folder(None, "Work").await;
    for actor in [&family.member, &family.admin] {
        assert!(folders::list(db, actor).await.unwrap().is_empty());
        let created = folders::create(db, actor, Some(&id), "Inside").await;
        assert_eq!(outcome(created), "not found");
        let renamed = folders::rename(db, actor, &id, "Mine").await;
        assert_eq!(outcome(renamed), "not found");
        assert_eq!(
            outcome(folders::move_to(db, actor, &id, None).await),
            "not found"
        );
        let own = folders::create(db, actor, None, "Own").await.unwrap().id;
        let moved = folders::move_to(db, actor, &own, Some(&id)).await;
        assert_eq!(outcome(moved), "not found");
        assert_eq!(outcome(folders::delete(db, actor, &id).await), "not found");
    }
    let folders = folders::list(db, &family.owner).await.unwrap();
    assert_eq!((folders.len(), folders[0].name.as_str()), (1, "Work"));
}

#[tokio::test]
async fn a_folder_cannot_be_moved_into_itself() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let chain = family.chain("Folder", 3).await;
    for target in &chain {
        let moved = folders::move_to(db, owner, &chain[0], Some(target)).await;
        assert_eq!(outcome(moved), "invalid");
    }
    // Upwards is fine, under a name that is free there.
    folders::rename(db, owner, &chain[2], "Last").await.unwrap();
    let top = folders::move_to(db, owner, &chain[2], Some(&chain[0])).await;
    assert_eq!(top.unwrap().parent_id.as_ref(), Some(&chain[0]));
}

#[tokio::test]
async fn folders_have_at_most_eight_levels() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let deep = family.chain("Deep", 8).await;
    let ninth = folders::create(db, owner, Some(&deep[7]), "Ninth").await;
    assert_eq!(outcome(ninth), "invalid");

    // The subfolders count too: 6 levels and 3 more do not fit, 5 and 3 do.
    let small = family.chain("Small", 3).await;
    let moved = folders::move_to(db, owner, &small[0], Some(&deep[5])).await;
    assert_eq!(outcome(moved), "invalid");
    let moved = folders::move_to(db, owner, &small[0], Some(&deep[4])).await;
    assert_eq!(outcome(moved), "ok");
}

#[tokio::test]
async fn only_an_empty_folder_can_be_deleted() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let chain = family.chain("Folder", 2).await;
    assert_eq!(
        outcome(folders::delete(db, owner, &chain[0]).await),
        "invalid"
    );

    let note = NewNote {
        folder_id: Some(chain[1].clone()),
        ..new_note("Note", "text", Private)
    };
    let id = service::create(db, owner, note).await.unwrap().info.id;
    assert_eq!(
        outcome(folders::delete(db, owner, &chain[1]).await),
        "invalid"
    );
    let filter = NoteFilter {
        folder_id: Some(chain[1].clone()),
        ..NoteFilter::default()
    };
    let page = service::list(db, owner, filter, None, 10).await.unwrap();
    assert_eq!(page.notes.len(), 1);

    trash::put(db, owner, &id).await.unwrap();
    folders::delete(db, owner, &chain[1]).await.unwrap();
    folders::delete(db, owner, &chain[0]).await.unwrap();
    let restored = trash::restore(db, owner, &id).await.unwrap();
    assert_eq!(restored.info.folder_id, None);
}

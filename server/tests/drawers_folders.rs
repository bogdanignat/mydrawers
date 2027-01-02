mod common;

use common::{
    drawers::{add, fields, new_drawer, share_with, stored, titled},
    family::Family,
};
use mydrawers::{
    auth::session,
    config::{S3Config, StorageConfig},
    drawers::{
        FileError, Result,
        batch::{self, RevertItem},
        files::{self, NewFile},
        folders, item_move, items,
        model::{
            Actor, Folder, FolderFilter, Item, ItemFilter, ItemQuery, ItemUpdate,
            Visibility::{self, Private, Shared},
        },
        query, revisions, trash,
    },
    repo::members,
    secret::Secret,
    storage::Storage,
};
use serde_json::{from_value, json};
use sqlx::SqlitePool;

const NO_DRAWER: &str = "This drawer does not exist.";
const NO_FOLDER: &str = "This folder does not exist.";
const TAKEN: &str = "There is already a folder with this name here.";
const TOO_DEEP: &str = "Folders can be nested at most 8 levels deep.";

/// A family and one drawer of its owner.
struct Home {
    family: Family,
    drawer: String,
}

impl Home {
    async fn new(visibility: Visibility) -> Self {
        let family = Family::new().await;
        let drawer = drawer(&family, visibility).await;
        Self { family, drawer }
    }

    /// What most calls start with.
    fn parts(&self) -> (&SqlitePool, &Actor, &str) {
        (self.family.db(), &self.family.owner, &self.drawer)
    }

    async fn folder(&self, parent_id: Option<&str>, name: &str) -> String {
        let (db, owner, drawer) = self.parts();
        let folder = folders::create(db, owner, drawer, parent_id, name).await;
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

    /// A folder in another drawer of the same owner.
    async fn foreign_folder(&self) -> Folder {
        let (db, owner, _) = self.parts();
        let other = drawer(&self.family, Private).await;
        let folder = folders::create(db, owner, &other, None, "Cars").await;
        folder.unwrap()
    }

    async fn item(&self, folder_id: Option<&str>, new: ItemUpdate) -> String {
        let (db, owner, drawer) = self.parts();
        let new = vec![(new, folder_id.map(str::to_owned))];
        let created = items::create_with_folders(db, owner, drawer, new).await;
        created.unwrap().remove(0).id
    }

    async fn trashed_item(&self, folder_id: Option<&str>, new: ItemUpdate) -> String {
        let (db, owner, drawer) = self.parts();
        let id = [self.item(folder_id, new).await];
        trash::put_items(db, owner, drawer, &id).await.unwrap();
        let [id] = id;
        id
    }

    async fn move_all(&self, ids: &[&str], folder_id: Option<&str>) -> Result<Vec<Item>> {
        let (db, owner, drawer) = self.parts();
        let ids: Vec<_> = ids.iter().map(|id| id.to_string()).collect();
        item_move::move_many(db, owner, drawer, &ids, folder_id).await
    }

    /// Also of an item in the trash.
    async fn folder_of(&self, item_id: &str) -> Option<String> {
        let folder = sqlx::query_scalar("SELECT folder_id FROM drawer_items WHERE id = ?");
        let folder = folder.bind(item_id).fetch_one(self.family.db()).await;
        folder.unwrap()
    }

    async fn item_count(&self) -> i64 {
        let count = "SELECT COUNT(*) FROM drawer_items";
        self.family.app.number(count).await
    }

    /// How each kind of change goes for this actor. If all are allowed, the folder is deleted.
    async fn changes(&self, actor: &Actor, folder: &str, item: &str) -> [String; 4] {
        let (db, _, drawer) = self.parts();
        let new_name = format!("New {folder}");
        [
            outcome(folders::create(db, actor, drawer, None, &new_name).await),
            outcome(folders::rename(db, actor, drawer, folder, "Renamed").await),
            outcome(item_move::move_one(db, actor, drawer, item, None).await),
            outcome(folders::delete(db, actor, drawer, folder).await),
        ]
    }
}

async fn drawer(family: &Family, visibility: Visibility) -> String {
    let spec = from_value(json!({
        "layout": "list",
        "fields": [{ "key": "pages", "label": "Pages", "kind": "number", "unit": "p" }],
    }));
    let drawer = new_drawer(family, &family.owner, visibility, spec.unwrap());
    drawer.await.id
}

fn outcome<T>(result: Result<T>) -> String {
    result.map_or_else(|error| error.to_string(), |_| "ok".to_owned())
}

#[tokio::test]
async fn names_are_unique_in_their_parent() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    let school = home.folder(None, " Școală ").await;
    for same in ["Școală", "ȘCOALĂ", "s\u{326}coala\u{306}"] {
        let created = folders::create(db, owner, drawer, None, same).await;
        assert_eq!(outcome(created), TAKEN, "{same}");
    }
    let inner = home.folder(Some(&school), "Școală").await;
    let moved = folders::move_to(db, owner, drawer, &inner, None).await;
    assert_eq!(outcome(moved), TAKEN);
    let other = home.folder(None, "Other").await;
    let renamed = folders::rename(db, owner, drawer, &other, "școală").await;
    assert_eq!(outcome(renamed), TAKEN);
    // The case of its own name can change.
    let renamed = folders::rename(db, owner, drawer, &school, "ȘCOALĂ").await;
    assert_eq!(renamed.unwrap().name, "ȘCOALĂ");

    home.folder(None, &"ș".repeat(100)).await;
    let bad_name = "The folder name must have between 1 and 100 characters, on one line.";
    for name in ["", " ", "a\nb", &"a".repeat(101)] {
        let created = folders::create(db, owner, drawer, None, name).await;
        assert_eq!(outcome(created), bad_name, "{name:?}");
        let renamed = folders::rename(db, owner, drawer, &other, name).await;
        assert_eq!(outcome(renamed), bad_name, "{name:?}");
    }
}

#[tokio::test]
async fn folders_have_at_most_eight_levels() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    let deep = home.chain("Deep", 8).await;
    let ninth = folders::create(db, owner, drawer, Some(&deep[7]), "Ninth").await;
    assert_eq!(outcome(ninth), TOO_DEEP);

    // The subfolders count too: 6 levels and 3 more do not fit, 5 and 3 do.
    let small = home.chain("Small", 3).await;
    let moved = folders::move_to(db, owner, drawer, &small[0], Some(&deep[5])).await;
    assert_eq!(outcome(moved), TOO_DEEP);
    let moved = folders::move_to(db, owner, drawer, &small[0], Some(&deep[4])).await;
    assert_eq!(outcome(moved), "ok");
}

#[tokio::test]
async fn a_drawer_has_at_most_200_folders() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    for number in 0..200 {
        home.folder(None, &number.to_string()).await;
    }
    let created = folders::create(db, owner, drawer, None, "One more").await;
    assert_eq!(outcome(created), "A drawer can have at most 200 folders.");
    let all = folders::list(db, owner, drawer).await.unwrap();
    assert_eq!(all.len(), 200);
    // Each drawer has its own limit.
    home.foreign_folder().await;
}

#[tokio::test]
async fn a_folder_cannot_be_moved_into_itself() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    let chain = home.chain("Folder", 3).await;
    for target in &chain {
        let moved = folders::move_to(db, owner, drawer, &chain[0], Some(target)).await;
        assert_eq!(outcome(moved), "A folder cannot be moved into itself.");
    }
}

#[tokio::test]
async fn only_an_empty_folder_can_be_deleted() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    let chain = home.chain("Receipts", 2).await;
    let item = home.item(Some(&chain[1]), titled("Lamp")).await;
    // One has a subfolder, the other an item.
    for folder in &chain {
        let deleted = folders::delete(db, owner, drawer, folder).await;
        assert_eq!(outcome(deleted), "Only an empty folder can be deleted.");
    }

    let trashed = trash::put_items(db, owner, drawer, std::slice::from_ref(&item)).await;
    trashed.unwrap();
    assert_eq!(home.folder_of(&item).await.as_ref(), Some(&chain[1]));
    for folder in chain.iter().rev() {
        let deleted = folders::delete(db, owner, drawer, folder).await;
        assert_eq!(outcome(deleted), "ok");
    }
    assert_eq!(home.folder_of(&item).await, None);
    let restored = trash::restore_item(db, owner, drawer, &item).await;
    restored.unwrap();
}

#[tokio::test]
async fn items_in_the_trash_are_not_counted() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    let chain = home.chain("Books", 2).await;
    let only_trashed = home.folder(None, "Old").await;
    for folder in [Some(&chain[0]), Some(&chain[0]), Some(&chain[1]), None] {
        home.item(folder.map(String::as_str), titled("Lamp")).await;
    }
    for folder in [&chain[0], &only_trashed] {
        home.trashed_item(Some(folder), titled("Old")).await;
    }
    let counts = folders::item_counts(db, owner, drawer).await.unwrap();
    let expected = [(chain[0].clone(), 2), (chain[1].clone(), 1)];
    assert_eq!(counts, expected.into());
}

#[tokio::test]
async fn folders_of_another_drawer_do_not_exist() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    let foreign = home.foreign_folder().await.id;
    // The same name is free in each drawer.
    let own = home.folder(None, "Cars").await;
    let item = home.item(Some(&own), titled("Lamp")).await;
    for id in [&*foreign, "unknown"] {
        for refused in [
            outcome(folders::create(db, owner, drawer, Some(id), "New").await),
            outcome(folders::rename(db, owner, drawer, id, "New").await),
            outcome(folders::move_to(db, owner, drawer, &own, Some(id)).await),
            outcome(folders::delete(db, owner, drawer, id).await),
            outcome(home.move_all(&[&item], Some(id)).await),
            outcome(item_move::move_one(db, owner, drawer, &item, Some(id)).await),
        ] {
            assert_eq!(refused, NO_FOLDER, "{id}");
        }
        for folder in [FolderFilter::Direct, FolderFilter::Subtree] {
            let filter = ItemFilter {
                folder: Some(folder(id.to_owned())),
                ..ItemFilter::default()
            };
            let listed = items::list(db, owner, drawer, &filter).await;
            assert_eq!(outcome(listed), NO_FOLDER, "{id}");
        }
        // All or none.
        let inside = (titled("Refused"), Some(id.to_owned()));
        let new = vec![(titled("Fine"), None), inside];
        let created = items::create_with_folders(db, owner, drawer, new).await;
        assert_eq!(outcome(created), format!("items[1]: {NO_FOLDER}"));
    }
    assert_eq!(home.item_count().await, 1);
    assert_eq!(home.folder_of(&item).await, Some(own));
}

#[tokio::test]
async fn the_database_refuses_what_the_services_should_not_do() {
    let home = Home::new(Private).await;
    let db = home.family.db();
    let chain = home.chain("Home", 2).await;
    let item = home.item(Some(&chain[1]), titled("Lamp")).await;
    let foreign = home.foreign_folder().await;
    let insert = "INSERT INTO drawer_items (id, drawer_id, title, search_key, version, last_actor_type,
                                  last_actor_id, last_actor_label, created_at, updated_at, folder_id)
        SELECT 'copy', drawer_id, title, search_key, version, last_actor_type, last_actor_id,
               last_actor_label, created_at, updated_at, ? FROM drawer_items WHERE id = ?";
    for (sql, value) in [
        (insert, &foreign.id),
        (
            "UPDATE drawer_items SET folder_id = ? WHERE id = ?",
            &foreign.id,
        ),
        (
            "UPDATE drawer_items SET drawer_id = ? WHERE id = ?",
            &foreign.drawer_id,
        ),
    ] {
        let changed = sqlx::query(sql).bind(value).bind(&item).execute(db).await;
        let error = changed.unwrap_err();
        let message = error.as_database_error().unwrap().message();
        assert_eq!(message, "folder belongs to another drawer", "{sql}");
    }

    let delete = sqlx::query("DELETE FROM drawer_folders WHERE id = ?").bind(&chain[0]);
    let error = delete.execute(db).await.unwrap_err();
    let error = error.as_database_error().unwrap();
    assert!(error.is_foreign_key_violation(), "{error}");
}

#[tokio::test]
async fn whoever_sees_the_drawer_organizes_it() {
    let home = Home::new(Shared).await;
    let (db, _, drawer) = home.parts();
    let (member, admin) = (&home.family.member, &home.family.admin);
    let new = async || {
        let folder = home.folder(None, "Cars").await;
        let item = home.item(Some(&folder), titled("Lamp")).await;
        (folder, item)
    };
    for actor in [member, admin] {
        let (folder, item) = new().await;
        assert_eq!(home.changes(actor, &folder, &item).await, ["ok"; 4]);
    }
    share_with(&home.family, drawer, &[member]).await;
    let (folder, item) = new().await;
    assert_eq!(home.changes(member, &folder, &item).await, ["ok"; 4]);

    // Now private: the admin is not one of the chosen members, then nobody is.
    let (folder, item) = new().await;
    assert_eq!(home.changes(admin, &folder, &item).await, [NO_DRAWER; 4]);
    share_with(&home.family, drawer, &[]).await;
    for stranger in [member, admin] {
        let changes = home.changes(stranger, &folder, &item).await;
        assert_eq!(changes, [NO_DRAWER; 4]);
        let listed = folders::list(db, stranger, drawer).await;
        assert_eq!(outcome(listed), NO_DRAWER);
        let counted = folders::item_counts(db, stranger, drawer).await;
        assert_eq!(outcome(counted), NO_DRAWER);
    }

    share_with(&home.family, drawer, &[member]).await;
    assert!(members::disable(db, &member.user.id).await.unwrap());
    let changes = home.changes(member, &folder, &item).await;
    assert_eq!(changes, ["You are not allowed to do this."; 4]);
    assert_eq!(home.folder_of(&item).await, Some(folder));
}

#[tokio::test]
async fn a_drawer_is_deleted_with_its_nested_folders() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    let chain = home.chain("Home", 3).await;
    home.item(Some(&chain[2]), titled("Lamp")).await;
    home.item(Some(&chain[2]), titled("Desk")).await;
    home.trashed_item(Some(&chain[1]), titled("Old")).await;
    home.foreign_folder().await;

    trash::put_drawer(db, owner, drawer).await.unwrap();
    trash::purge_drawer(db, owner, drawer).await.unwrap();
    let left = "SELECT (SELECT COUNT(*) FROM drawers) || ' ' || (SELECT COUNT(*) FROM drawer_items)
        || ' ' || (SELECT group_concat(name) FROM drawer_folders)";
    let left: String = sqlx::query_scalar(left).fetch_one(db).await.unwrap();
    assert_eq!(left, "1 0 Cars");
}

#[tokio::test]
async fn items_are_moved_all_or_none() {
    let home = Home::new(Private).await;
    let (_, owner, _) = home.parts();
    let cars = home.folder(None, "Cars").await;
    let first = home.item(None, titled("First")).await;
    let second = home.item(Some(&cars), titled("Second")).await;
    let trashed = home.trashed_item(None, titled("Old")).await;
    let other = home.foreign_folder().await.drawer_id;
    let elsewhere = add(&home.family, owner, &other, titled("Elsewhere"))
        .await
        .id;
    for id in [&*trashed, &*elsewhere, "unknown"] {
        // The index counts the ids that were sent twice.
        let moved = home.move_all(&[&first, &first, id], Some(&cars)).await;
        assert_eq!(outcome(moved), "item_ids[2]: This item does not exist.");
    }
    for count in [0, 101] {
        let moved = home.move_all(&vec![&*first; count], Some(&cars)).await;
        assert_eq!(outcome(moved), "Send between 1 and 100 items at once.");
    }
    assert_eq!(home.folder_of(&first).await, None);

    // Each id counts once, in the order sent; what is already there stays as it is.
    let cars = Some(&*cars);
    for (folder, versions) in [(cars, [1, 2]), (cars, [1, 2]), (None, [2, 3])] {
        let moved = home.move_all(&[&second, &first, &second], folder).await;
        let moved = moved.unwrap();
        let places = moved.iter();
        let places = places.map(|item| (&item.id, item.folder_id.as_deref(), item.version));
        let expected = [
            (&second, folder, versions[0]),
            (&first, folder, versions[1]),
        ];
        assert_eq!(places.collect::<Vec<_>>(), expected);
    }
}

#[tokio::test]
async fn the_history_of_an_item_does_not_have_its_folder() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    let (cars, books) = (
        home.folder(None, "Cars").await,
        home.folder(None, "Books").await,
    );
    let item = home.item(Some(&books), titled("Lamp")).await;
    let updated = items::update(db, owner, &item, 1, titled("Desk")).await;
    updated.unwrap();
    home.move_all(&[&item], Some(&cars)).await.unwrap();
    let listed = revisions::list(db, owner, drawer, &item).await.unwrap();
    assert_eq!(listed.len(), 1);

    let revert = RevertItem {
        item_id: item.clone(),
        version: 1,
        expected_version: 3,
    };
    let reverted = batch::revert_items(db, owner, drawer, vec![revert]).await;
    reverted.unwrap();
    // The old content, in the folder where the item is now.
    let now = items::read(db, owner, &item).await.unwrap();
    let expected = ("Lamp", Some(cars), 4);
    assert_eq!((&*now.content.title, now.folder_id, now.version), expected);
}

#[tokio::test]
async fn items_are_found_and_added_up_by_folder() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    let chain = home.chain("Books", 3).await;
    let beside = home.folder(None, "Beside").await;
    let new = |title: &str, pages: &str| ItemUpdate {
        title: Some(title.to_owned()),
        ..fields(&[("pages", pages)])
    };
    home.item(None, new("root", "1000")).await;
    home.item(Some(&chain[0]), new("a", "0.1")).await;
    home.item(Some(&chain[1]), new("b", "0.2")).await;
    home.item(Some(&chain[2]), new("c", "300")).await;
    home.item(Some(&beside), new("z", "4000")).await;
    home.trashed_item(Some(&chain[1]), new("old", "50000"))
        .await;

    for (folder, expected, sum) in [
        (None, "a b c root z", "5300.3"),
        (Some(FolderFilter::Root), "root", "1000"),
        (Some(FolderFilter::Direct(chain[0].clone())), "a", "0.1"),
        (
            Some(FolderFilter::Subtree(chain[0].clone())),
            "a b c",
            "300.3",
        ),
        (
            Some(FolderFilter::Subtree(chain[1].clone())),
            "b c",
            "300.2",
        ),
    ] {
        let query = ItemQuery {
            filter: ItemFilter {
                folder,
                ..ItemFilter::default()
            },
            sum_field: Some("pages".to_owned()),
            ..ItemQuery::default()
        };
        let found = query::in_drawer(db, owner, drawer, &query).await.unwrap();
        let mut titles: Vec<_> = found.items.iter().map(|it| &*it.content.title).collect();
        titles.sort();
        assert_eq!(titles.join(" "), expected);
        let groups = found.totals.unwrap().groups;
        assert_eq!(groups[0].sum.to_string(), sum, "{expected}");
    }
}

/// A storage that does not answer.
fn unreachable_storage() -> Storage {
    let s3 = S3Config {
        endpoint: "http://127.0.0.1:1".parse().unwrap(),
        bucket: "bucket".to_owned(),
        region: "us-east-1".to_owned(),
        access_key_id: "id".to_owned(),
        secret_access_key: Secret::new("secret".to_owned()),
    };
    Storage::s3(StorageConfig { s3, quota_gb: 2 }).unwrap()
}

#[tokio::test]
async fn files_are_uploaded_to_a_folder() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = home.parts();
    let cars = home.folder(None, "Cars").await;
    let token = session::create(db, &owner.user.id, None).await;
    let token = token.unwrap().unwrap().expose().to_owned();
    let upload = async |storage: &Storage, folder: &str| {
        let batch = ["one.pdf", "two.pdf"].map(|name| NewFile::new(name, "content".into()));
        let (session, folder, batch) = (Some(&*token), Some(folder), batch.into());
        files::upload_to_new_items(db, storage, owner, session, drawer, folder, batch).await
    };

    let storage = Storage::in_memory();
    upload(&storage, &cars).await.unwrap();
    let foreign = home.foreign_folder().await.id;
    let error = upload(&storage, &foreign).await.unwrap_err();
    assert!(error.to_string().ends_with(NO_FOLDER), "{error}");
    // The item made for the file goes too.
    let error = upload(&unreachable_storage(), &cars).await.unwrap_err();
    assert!(matches!(error, FileError::StorageUnavailable), "{error:?}");

    let counts = folders::item_counts(db, owner, drawer).await.unwrap();
    assert_eq!(counts, [(cars, 2)].into());
    assert_eq!((home.item_count().await, stored(&storage)), (2, 2));
}

mod common;

use std::{fmt::Debug, slice::from_ref};

use common::{
    drawers::{add, fields, new_drawer, share_with, stored, titled},
    family::Family,
};
use mydrawers::{
    auth::session,
    config::{S3Config, StorageConfig},
    drawers::{
        Error, FileError, Result,
        batch::{self, RevertItem},
        files::{self, NewFile},
        folders, item_move, items,
        model::{
            Actor, Folder, FolderFilter, Item, ItemFilter, ItemQuery, ItemUpdate,
            Visibility::{self, Private, Shared},
        },
        query, revisions, search, trash,
    },
    repo::members,
    secret::Secret,
    storage::Storage,
};
use serde_json::{from_value, json};
use sqlx::{SqlitePool, sqlite::SqliteQueryResult};

const NO_DRAWER: &str = "This drawer does not exist.";
const NO_FOLDER: &str = "This folder does not exist.";
const NO_ITEM: &str = "This item does not exist.";
const FORBIDDEN: &str = "You are not allowed to do this.";
const TAKEN: &str = "There is already a folder with this name here.";
const BAD_NAME: &str = "The folder name must have between 1 and 100 characters, on one line.";
const TOO_DEEP: &str = "Folders can be nested at most 8 levels deep.";
const INTO_ITSELF: &str = "A folder cannot be moved into itself.";
const NOT_EMPTY: &str = "Only an empty folder can be deleted.";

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

    fn db(&self) -> &SqlitePool {
        self.family.db()
    }

    async fn folder(&self, parent_id: Option<&str>, name: &str) -> String {
        let (db, owner) = (self.db(), &self.family.owner);
        let folder = folders::create(db, owner, &self.drawer, parent_id, name).await;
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

    async fn all(&self) -> Vec<Folder> {
        let listed = folders::list(self.db(), &self.family.owner, &self.drawer).await;
        listed.unwrap()
    }

    /// An item in this folder. Returns its id.
    async fn item(&self, folder_id: &str) -> String {
        self.item_with(Some(folder_id), titled("Lamp")).await.id
    }

    async fn item_with(&self, folder_id: Option<&str>, new: ItemUpdate) -> Item {
        let new = vec![(new, folder_id.map(str::to_owned))];
        self.create(new).await.unwrap().remove(0)
    }

    async fn create(&self, new: Vec<(ItemUpdate, Option<String>)>) -> Result<Vec<Item>> {
        items::create_with_folders(self.db(), &self.family.owner, &self.drawer, new).await
    }

    async fn move_all(&self, ids: &[&str], folder_id: Option<&str>) -> Result<Vec<Item>> {
        let ids: Vec<_> = ids.iter().map(|id| id.to_string()).collect();
        let (db, owner) = (self.db(), &self.family.owner);
        item_move::move_many(db, owner, &self.drawer, &ids, folder_id).await
    }

    async fn move_one(&self, id: &str, folder_id: Option<&str>) -> Result<Item> {
        let (db, owner) = (self.db(), &self.family.owner);
        item_move::move_one(db, owner, &self.drawer, id, folder_id).await
    }

    async fn read(&self, id: &str) -> Item {
        let item = items::read(self.db(), &self.family.owner, id).await;
        item.unwrap()
    }

    /// A folder in another drawer of the same owner.
    async fn foreign_folder(&self) -> String {
        let second = drawer(&self.family, Private).await;
        let (db, owner) = (self.db(), &self.family.owner);
        let folder = folders::create(db, owner, &second, None, "Foreign").await;
        folder.unwrap().id
    }

    async fn item_count(&self) -> i64 {
        let app = &self.family.app;
        app.number("SELECT COUNT(*) FROM drawer_items").await
    }

    /// Directly in the database, which has its own checks.
    async fn put(&self, item_id: &str, folder_id: Option<&str>) -> sqlx::Result<SqliteQueryResult> {
        sqlx::query("UPDATE drawer_items SET folder_id = ? WHERE id = ?")
            .bind(folder_id)
            .bind(item_id)
            .execute(self.db())
            .await
    }

    async fn folder_of(&self, item_id: &str) -> Option<String> {
        sqlx::query_scalar("SELECT folder_id FROM drawer_items WHERE id = ?")
            .bind(item_id)
            .fetch_one(self.db())
            .await
            .unwrap()
    }

    async fn trash(&self, item_id: &String) {
        let (db, owner) = (self.db(), &self.family.owner);
        let moved = trash::put_items(db, owner, &self.drawer, from_ref(item_id)).await;
        moved.unwrap();
    }

    /// What this actor is told when he tries to change something in the drawer.
    async fn refused_changes(&self, actor: &Actor, folder: &str) -> [String; 5] {
        let (db, drawer) = (self.db(), &self.drawer);
        [
            refused(folders::create(db, actor, drawer, None, "New").await),
            refused(folders::rename(db, actor, drawer, folder, "New").await),
            refused(folders::move_to(db, actor, drawer, folder, None).await),
            refused(folders::update(db, actor, drawer, folder, Some("New"), Some(None)).await),
            refused(folders::delete(db, actor, drawer, folder).await),
        ]
    }
}

async fn drawer(family: &Family, visibility: Visibility) -> String {
    let spec = from_value(json!({ "layout": "list" })).unwrap();
    new_drawer(family, &family.owner, visibility, spec).await.id
}

fn refused<T: Debug>(result: Result<T>) -> String {
    result.unwrap_err().to_string()
}

fn names(folders: &[Folder]) -> Vec<&str> {
    folders.iter().map(|folder| folder.name.as_str()).collect()
}

/// The folder and the version of each item.
fn places(items: &[Item]) -> Vec<(Option<&str>, i64)> {
    let places = items.iter();
    places
        .map(|item| (item.folder_id.as_deref(), item.version))
        .collect()
}

fn in_folder(folder: FolderFilter) -> ItemFilter {
    ItemFilter {
        folder: Some(folder),
        ..ItemFilter::default()
    }
}

#[tokio::test]
async fn folders_are_created_renamed_moved_and_deleted() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = (home.db(), &home.family.owner, &home.drawer);
    assert!(home.all().await.is_empty());
    let warranties = home.folder(None, " warranties ").await;
    let cars = home.folder(None, "Cars").await;
    let receipts = folders::create(db, owner, drawer, Some(&cars), "Receipts").await;
    let receipts = receipts.unwrap();
    assert_eq!(receipts.drawer_id, *drawer);
    assert_eq!(receipts.parent_id.as_ref(), Some(&cars));
    assert_eq!(receipts.created_at, receipts.updated_at);
    // By name, without regard to case.
    assert_eq!(names(&home.all().await), ["Cars", "Receipts", "warranties"]);

    let id = &receipts.id;
    let renamed = folders::rename(db, owner, drawer, id, "Bills").await;
    let renamed = renamed.unwrap();
    assert_eq!(
        (renamed.name.as_str(), renamed.parent_id.as_ref()),
        ("Bills", Some(&cars))
    );
    for parent in [Some(warranties.as_str()), None] {
        let moved = folders::move_to(db, owner, drawer, id, parent).await;
        let moved = moved.unwrap();
        assert_eq!(
            (moved.name.as_str(), moved.parent_id.as_deref()),
            ("Bills", parent)
        );
    }

    let both = folders::update(db, owner, drawer, id, Some("2026"), Some(Some(&cars))).await;
    let both = both.unwrap();
    assert_eq!(
        (both.name.as_str(), both.parent_id.as_ref()),
        ("2026", Some(&cars))
    );
    // Both or none.
    let partly = folders::update(db, owner, drawer, id, Some("2027"), Some(Some(id))).await;
    assert_eq!(refused(partly), INTO_ITSELF);
    let nothing = folders::update(db, owner, drawer, id, None, None).await;
    assert_eq!(
        refused(nothing),
        "Send a new name or a new parent for the folder."
    );
    assert_eq!(names(&home.all().await), ["2026", "Cars", "warranties"]);

    for folder in [id, &cars, &warranties] {
        folders::delete(db, owner, drawer, folder).await.unwrap();
    }
    assert!(home.all().await.is_empty());
}

#[tokio::test]
async fn names_are_unique_in_their_parent() {
    let home = Home::new(Private).await;
    let (db, owner, drawer_id) = (home.db(), &home.family.owner, &home.drawer);
    let school = home.folder(None, "Școală").await;
    for same in ["Școală", "ȘCOALĂ", "s\u{326}coala\u{306}"] {
        let created = folders::create(db, owner, drawer_id, None, same).await;
        assert_eq!(refused(created), TAKEN, "{same}");
    }
    // Only the case and the encoding do not matter.
    home.folder(None, "Scoala").await;

    let inner = home.folder(Some(&school), "Școală").await;
    let moved = folders::move_to(db, owner, drawer_id, &inner, None).await;
    assert_eq!(refused(moved), TAKEN);
    let other = home.folder(None, "Other").await;
    let renamed = folders::rename(db, owner, drawer_id, &other, "școală").await;
    assert_eq!(refused(renamed), TAKEN);
    // The case of its own name can change.
    let renamed = folders::rename(db, owner, drawer_id, &school, "ȘCOALĂ").await;
    assert_eq!(renamed.unwrap().name, "ȘCOALĂ");
    let second = drawer(&home.family, Private).await;
    let created = folders::create(db, owner, &second, None, "Școală").await;
    created.unwrap();
}

#[tokio::test]
async fn names_have_one_line_of_at_most_100_characters() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = (home.db(), &home.family.owner, &home.drawer);
    let id = home.folder(None, &"ș".repeat(100)).await;
    let long = "a".repeat(101);
    for name in ["", " ", "a\nb", &long] {
        let created = folders::create(db, owner, drawer, None, name).await;
        assert_eq!(refused(created), BAD_NAME, "{name:?}");
        let renamed = folders::rename(db, owner, drawer, &id, name).await;
        assert_eq!(refused(renamed), BAD_NAME, "{name:?}");
    }
}

#[tokio::test]
async fn folders_have_at_most_eight_levels() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = (home.db(), &home.family.owner, &home.drawer);
    let deep = home.chain("Deep", 8).await;
    let ninth = folders::create(db, owner, drawer, Some(&deep[7]), "Ninth").await;
    assert_eq!(refused(ninth), TOO_DEEP);

    // The subfolders count too: 6 levels and 3 more do not fit, 5 and 3 do.
    let small = home.chain("Small", 3).await;
    let moved = folders::move_to(db, owner, drawer, &small[0], Some(&deep[5])).await;
    assert_eq!(refused(moved), TOO_DEEP);
    let moved = folders::move_to(db, owner, drawer, &small[0], Some(&deep[4])).await;
    moved.unwrap();
}

#[tokio::test]
async fn a_drawer_has_at_most_200_folders() {
    let home = Home::new(Private).await;
    let (db, owner) = (home.db(), &home.family.owner);
    for number in 0..200 {
        home.folder(None, &number.to_string()).await;
    }
    let created = folders::create(db, owner, &home.drawer, None, "One more").await;
    assert_eq!(refused(created), "A drawer can have at most 200 folders.");
    assert_eq!(home.all().await.len(), 200);
    // Each drawer has its own limit.
    let second = drawer(&home.family, Private).await;
    let created = folders::create(db, owner, &second, None, "One more").await;
    created.unwrap();
}

#[tokio::test]
async fn a_folder_cannot_be_moved_into_itself() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = (home.db(), &home.family.owner, &home.drawer);
    let chain = home.chain("Folder", 3).await;
    for target in &chain {
        let moved = folders::move_to(db, owner, drawer, &chain[0], Some(target)).await;
        assert_eq!(refused(moved), INTO_ITSELF);
    }
}

#[tokio::test]
async fn the_descendants_of_a_folder_are_on_any_level() {
    let home = Home::new(Private).await;
    let chain = home.chain("Home", 3).await;
    let beside = home.folder(Some(&chain[0]), "Garden").await;
    home.folder(None, "Cars").await;
    let all = home.all().await;

    let mut found = folders::descendant_ids(&all, &chain[0]);
    assert_eq!(found[0], chain[0]);
    found.sort();
    let mut expected = [chain.clone(), vec![beside]].concat();
    expected.sort();
    assert_eq!(found, expected);
    assert_eq!(folders::descendant_ids(&all, &chain[1]), chain[1..]);
    assert_eq!(folders::descendant_ids(&all, &chain[2]), chain[2..]);
}

#[tokio::test]
async fn only_an_empty_folder_can_be_deleted() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = (home.db(), &home.family.owner, &home.drawer);
    let chain = home.chain("Receipts", 2).await;
    let item = home.item(&chain[1]).await;
    for folder in &chain {
        let deleted = folders::delete(db, owner, drawer, folder).await;
        assert_eq!(refused(deleted), NOT_EMPTY);
    }
    assert_eq!(home.folder_of(&item).await.as_ref(), Some(&chain[1]));

    home.trash(&item).await;
    assert_eq!(home.folder_of(&item).await.as_ref(), Some(&chain[1]));
    folders::delete(db, owner, drawer, &chain[1]).await.unwrap();
    assert_eq!(home.folder_of(&item).await, None);
    trash::restore_item(db, owner, drawer, &item).await.unwrap();
    folders::delete(db, owner, drawer, &chain[0]).await.unwrap();
}

#[tokio::test]
async fn items_in_the_trash_are_not_counted() {
    let home = Home::new(Shared).await;
    let (db, drawer) = (home.db(), &home.drawer);
    let chain = home.chain("Books", 2).await;
    let only_trashed = home.folder(None, "Old").await;
    home.item(&chain[0]).await;
    home.item(&chain[0]).await;
    home.item(&chain[1]).await;
    for folder in [&chain[0], &only_trashed] {
        let item = home.item(folder).await;
        home.trash(&item).await;
    }
    add(&home.family, &home.family.owner, drawer, titled("Loose")).await;
    for actor in [&home.family.owner, &home.family.member] {
        let counts = folders::item_counts(db, actor, drawer).await.unwrap();
        let expected = [(chain[0].clone(), 2), (chain[1].clone(), 1)];
        assert_eq!(counts, expected.into());
    }
}

#[tokio::test]
async fn folders_of_another_drawer_do_not_exist() {
    let home = Home::new(Private).await;
    let (db, owner, drawer_id) = (home.db(), &home.family.owner, &home.drawer);
    let own = home.folder(None, "Own").await;
    let second = drawer(&home.family, Private).await;
    let foreign = folders::create(db, owner, &second, None, "Foreign").await;
    let foreign = foreign.unwrap().id;
    for id in [foreign.as_str(), "unknown"] {
        for result in [
            folders::create(db, owner, drawer_id, Some(id), "New").await,
            folders::rename(db, owner, drawer_id, id, "New").await,
            folders::move_to(db, owner, drawer_id, id, None).await,
            folders::move_to(db, owner, drawer_id, &own, Some(id)).await,
        ] {
            assert_eq!(refused(result), NO_FOLDER, "{id}");
        }
        let deleted = folders::delete(db, owner, drawer_id, id).await;
        assert_eq!(refused(deleted), NO_FOLDER, "{id}");
    }

    // The database refuses it too, whatever the services do.
    let item = home.item(&own).await;
    let updated = home.put(&item, Some(&foreign)).await.unwrap_err();
    let copy = "INSERT INTO drawer_items (id, drawer_id, title, search_key, version, last_actor_type,
                                  last_actor_id, last_actor_label, created_at, updated_at, folder_id)
        SELECT 'copy', drawer_id, title, search_key, version, last_actor_type, last_actor_id,
               last_actor_label, created_at, updated_at, ? FROM drawer_items WHERE id = ?";
    let insert = async |folder: &str| sqlx::query(copy).bind(folder).bind(&item).execute(db).await;
    let inserted = insert(&foreign).await.unwrap_err();
    let moved = sqlx::query("UPDATE drawer_items SET drawer_id = ? WHERE id = ?")
        .bind(&second)
        .bind(&item)
        .execute(db);
    let moved = moved.await.unwrap_err();
    for error in [updated, inserted, moved] {
        let message = error.as_database_error().unwrap().message();
        assert_eq!(message, "folder belongs to another drawer");
    }
    insert(&own).await.unwrap();
    assert_eq!(home.folder_of(&item).await, Some(own));
    home.put(&item, None).await.unwrap();
    assert_eq!(home.folder_of(&item).await, None);
}

#[tokio::test]
async fn whoever_sees_the_drawer_changes_its_folders() {
    let home = Home::new(Shared).await;
    let (db, drawer) = (home.db(), &home.drawer);
    let Family {
        owner,
        member,
        admin,
        ..
    } = &home.family;
    let parent = home.folder(None, "Parent").await;
    let change = async |actor| {
        let created = folders::create(db, actor, drawer, None, "New").await;
        let id = created.unwrap().id;
        let renamed = folders::rename(db, actor, drawer, &id, "Renamed").await;
        renamed.unwrap();
        let moved = folders::move_to(db, actor, drawer, &id, Some(&parent)).await;
        moved.unwrap();
        let listed = folders::list(db, actor, drawer).await.unwrap();
        assert_eq!(names(&listed), ["Parent", "Renamed"]);
        folders::delete(db, actor, drawer, &id).await.unwrap();
    };
    for actor in [owner, member, admin] {
        change(actor).await;
    }
    share_with(&home.family, drawer, &[member]).await;
    change(member).await;

    // Now private: the admin is not one of the chosen members.
    share_with(&home.family, drawer, &[]).await;
    for stranger in [member, admin] {
        let listed = folders::list(db, stranger, drawer).await;
        assert_eq!(refused(listed), NO_DRAWER);
        let counted = folders::item_counts(db, stranger, drawer).await;
        assert_eq!(refused(counted), NO_DRAWER);
        let refused = home.refused_changes(stranger, &parent).await;
        assert_eq!(refused, [NO_DRAWER; 5]);
    }
    assert_eq!(names(&home.all().await), ["Parent"]);
}

#[tokio::test]
async fn a_disabled_user_changes_nothing() {
    let home = Home::new(Shared).await;
    let member = &home.family.member;
    let folder = home.folder(None, "Cars").await;
    let disabled = members::disable(home.db(), &member.user.id).await;
    assert!(disabled.unwrap());
    let refused = home.refused_changes(member, &folder).await;
    assert_eq!(refused, [FORBIDDEN; 5]);
    assert_eq!(names(&home.all().await), ["Cars"]);
}

#[tokio::test]
async fn a_drawer_is_deleted_with_its_nested_folders() {
    let home = Home::new(Private).await;
    let (db, owner, drawer_id) = (home.db(), &home.family.owner, &home.drawer);
    let chain = home.chain("Home", 3).await;
    home.item(&chain[2]).await;
    home.item(&chain[2]).await;
    let trashed = home.item(&chain[1]).await;
    home.trash(&trashed).await;
    let second = drawer(&home.family, Private).await;
    let kept = folders::create(db, owner, &second, None, "Kept").await;
    kept.unwrap();

    trash::put_drawer(db, owner, drawer_id).await.unwrap();
    trash::purge_drawer(db, owner, drawer_id).await.unwrap();
    let left = "SELECT (SELECT COUNT(*) FROM drawers) || ' ' || (SELECT COUNT(*) FROM drawer_items)
        || ' ' || (SELECT group_concat(name) FROM drawer_folders)";
    let left: String = sqlx::query_scalar(left).fetch_one(db).await.unwrap();
    assert_eq!(left, "1 0 Kept");
}

#[tokio::test]
async fn the_database_keeps_a_folder_that_has_others() {
    let home = Home::new(Private).await;
    let chain = home.chain("Home", 2).await;
    let delete = async |id: &str| {
        let sql = "DELETE FROM drawer_folders WHERE id = ?";
        sqlx::query(sql).bind(id).execute(home.db()).await
    };
    let error = delete(&chain[0]).await.unwrap_err();
    let error = error.as_database_error().unwrap();
    assert!(error.is_foreign_key_violation(), "{error}");
    delete(&chain[1]).await.unwrap();
    delete(&chain[0]).await.unwrap();
}

#[tokio::test]
async fn items_are_created_in_folders() {
    let home = Home::new(Private).await;
    let cars = home.folder(None, "Cars").await;
    let new = vec![(titled("Oil"), Some(cars.clone())), (titled("Loose"), None)];
    let created = home.create(new).await.unwrap();
    assert_eq!(places(&created), [(Some(&*cars), 1), (None, 1)]);

    // All or none.
    let foreign = home.foreign_folder().await;
    for folder in [foreign.as_str(), "unknown"] {
        let new = vec![
            (titled("Fine"), Some(cars.clone())),
            (titled("Refused"), Some(folder.to_owned())),
        ];
        let error = home.create(new).await.unwrap_err();
        let Error::At { list, index, error } = error else {
            panic!("{error:?}");
        };
        assert_eq!((list, index), ("items", 1));
        assert!(matches!(*error, Error::NotFound("folder")), "{error:?}");
    }
    assert_eq!(home.item_count().await, 2);
}

#[tokio::test]
async fn items_are_moved_between_folders() {
    let home = Home::new(Private).await;
    let cars = home.folder(None, "Cars").await;
    let books = home.folder(None, "Books").await;
    let first = home.item_with(None, titled("First")).await.id;
    let second = home.item_with(Some(&cars), titled("Second")).await.id;

    // Each id counts once, in the order sent; what is already there stays as it is.
    let both = [&*second, &*first, &*second];
    for _ in 0..2 {
        let moved = home.move_all(&both, Some(&cars)).await.unwrap();
        assert_eq!([&moved[0].id, &moved[1].id], [&second, &first]);
        assert_eq!(places(&moved), [(Some(&*cars), 1), (Some(&*cars), 2)]);
    }
    let moved = home.move_all(&both, Some(&books)).await.unwrap();
    assert_eq!(places(&moved), [(Some(&*books), 2), (Some(&*books), 3)]);
    for _ in 0..2 {
        let moved = home.move_all(&both, None).await.unwrap();
        assert_eq!(places(&moved), [(None, 3), (None, 4)]);
    }

    for (folder, version) in [(Some(&*cars), 5), (Some(&*cars), 5), (None, 6), (None, 6)] {
        let moved = home.move_one(&first, folder).await.unwrap();
        assert_eq!(places(&[moved]), [(folder, version)]);
        assert_eq!(places(&[home.read(&first).await]), [(folder, version)]);
    }
}

#[tokio::test]
async fn items_are_moved_all_or_none() {
    let home = Home::new(Private).await;
    let (db, owner) = (home.db(), &home.family.owner);
    let cars = home.folder(None, "Cars").await;
    let item = home.item_with(None, titled("Lamp")).await.id;
    let trashed = home.item_with(None, titled("Old")).await.id;
    home.trash(&trashed).await;
    let second = drawer(&home.family, Private).await;
    let elsewhere = add(&home.family, owner, &second, titled("Elsewhere")).await;

    for refused_id in [trashed.as_str(), &elsewhere.id, "unknown"] {
        let moved = home
            .move_all(&[&item, &item, refused_id], Some(&cars))
            .await;
        // The index counts the ids that were sent twice.
        assert_eq!(refused(moved), format!("item_ids[2]: {NO_ITEM}"));
        let moved = home.move_one(refused_id, Some(&cars)).await;
        assert_eq!(refused(moved), NO_ITEM);
    }
    let foreign = home.foreign_folder().await;
    for folder in [foreign.as_str(), "unknown"] {
        let moved = home.move_all(&[&item], Some(folder)).await;
        assert_eq!(refused(moved), NO_FOLDER);
        let moved = home.move_one(&item, Some(folder)).await;
        assert_eq!(refused(moved), NO_FOLDER);
    }
    for count in [0, 101] {
        let moved = home.move_all(&vec![&*item; count], Some(&cars)).await;
        assert_eq!(refused(moved), "Send between 1 and 100 items at once.");
    }
    assert_eq!(places(&[home.read(&item).await]), [(None, 1)]);

    // The drawer is private.
    let (stranger, ids) = (&home.family.member, from_ref(&item));
    let moved = item_move::move_many(db, stranger, &home.drawer, ids, Some(&cars)).await;
    assert_eq!(refused(moved), NO_DRAWER);
    let moved = item_move::move_one(db, stranger, &home.drawer, &item, None).await;
    assert_eq!(refused(moved), NO_DRAWER);
}

#[tokio::test]
async fn whoever_sees_the_drawer_moves_its_items() {
    let home = Home::new(Shared).await;
    let (db, member) = (home.db(), &home.family.member);
    let cars = home.folder(None, "Cars").await;
    let item = home.item_with(None, titled("Lamp")).await.id;
    let moved = item_move::move_one(db, member, &home.drawer, &item, Some(&cars)).await;
    let moved = moved.unwrap();
    assert_eq!(moved.last_actor.label, member.label);
    assert_eq!(places(&[moved]), [(Some(&*cars), 2)]);

    assert!(members::disable(db, &member.user.id).await.unwrap());
    let moved = item_move::move_one(db, member, &home.drawer, &item, None).await;
    assert_eq!(refused(moved), FORBIDDEN);
}

#[tokio::test]
async fn the_history_of_an_item_does_not_have_its_folder() {
    let home = Home::new(Private).await;
    let (db, owner, drawer) = (home.db(), &home.family.owner, &home.drawer);
    let cars = home.folder(None, "Cars").await;
    let books = home.folder(None, "Books").await;
    let item = home.item(&cars).await;
    home.move_one(&item, Some(&books)).await.unwrap();
    let listed = revisions::list(db, owner, drawer, &item).await.unwrap();
    assert!(listed.is_empty());

    let updated = items::update(db, owner, &item, 2, titled("Desk")).await;
    assert_eq!(places(&[updated.unwrap()]), [(Some(&*books), 3)]);
    home.move_one(&item, Some(&cars)).await.unwrap();
    let revert = RevertItem {
        item_id: item.clone(),
        version: 2,
        expected_version: 4,
    };
    let reverted = batch::revert_items(db, owner, drawer, vec![revert]).await;
    reverted.unwrap();
    // The old content, in the folder where the item is now.
    let now = home.read(&item).await;
    assert_eq!(now.content.title, "Lamp");
    assert_eq!(places(&[now]), [(Some(&*cars), 5)]);
}

#[tokio::test]
async fn items_are_found_by_folder() {
    let mut home = Home::new(Private).await;
    let spec = json!({
        "layout": "list",
        "fields": [{ "key": "pages", "label": "Pages", "kind": "number", "unit": "p" }],
    });
    let (spec, owner) = (from_value(spec).unwrap(), &home.family.owner);
    home.drawer = new_drawer(&home.family, owner, Private, spec).await.id;
    let (db, owner, drawer) = (home.db(), &home.family.owner, &home.drawer);
    let chain = home.chain("Books", 3).await;
    let beside = home.folder(None, "Beside").await;
    let empty = home.folder(None, "Empty").await;
    for (title, folder, pages) in [
        ("root", None, "1000"),
        ("a", Some(&chain[0]), "1"),
        ("b", Some(&chain[1]), "20"),
        ("c", Some(&chain[2]), "300"),
        ("z", Some(&beside), "4000"),
    ] {
        let new = ItemUpdate {
            title: Some(title.to_owned()),
            ..fields(&[("pages", pages)])
        };
        home.item_with(folder.map(String::as_str), new).await;
    }
    let trashed = home.item(&chain[1]).await;
    home.trash(&trashed).await;

    let (direct, subtree) = (FolderFilter::Direct, FolderFilter::Subtree);
    for (folder, expected, sum) in [
        (None, "a b c root z", "5321"),
        (Some(FolderFilter::Root), "root", "1000"),
        (Some(direct(chain[0].clone())), "a", "1"),
        (Some(direct(chain[1].clone())), "b", "20"),
        (Some(direct(empty.clone())), "", ""),
        (Some(subtree(chain[0].clone())), "a b c", "321"),
        (Some(subtree(chain[1].clone())), "b c", "320"),
        (Some(subtree(chain[2].clone())), "c", "300"),
        (Some(subtree(empty)), "", ""),
    ] {
        let query = ItemQuery {
            filter: ItemFilter {
                folder,
                ..ItemFilter::default()
            },
            sum_field: Some("pages".to_owned()),
            ..ItemQuery::default()
        };
        let listed = items::list(db, owner, drawer, &query.filter).await.unwrap();
        let found = query::in_drawer(db, owner, drawer, &query).await.unwrap();
        assert_eq!(found.total_matches, found.items.len() as i64);
        assert!(!listed.has_more && !found.has_more);
        for items in [&listed.items, &found.items] {
            let mut titles: Vec<_> = items.iter().map(|item| &*item.content.title).collect();
            titles.sort();
            assert_eq!(titles.join(" "), expected, "{:?}", query.filter);
        }
        let groups = found.totals.unwrap().groups;
        let sums: Vec<_> = groups.iter().map(|group| group.sum.to_string()).collect();
        assert_eq!(sums.join(" "), sum, "{:?}", query.filter);
    }

    // The totals are of all pages.
    let query = ItemQuery {
        filter: ItemFilter {
            limit: Some(1),
            ..in_folder(subtree(chain[0].clone()))
        },
        sum_field: Some("pages".to_owned()),
        ..ItemQuery::default()
    };
    let page = query::in_drawer(db, owner, drawer, &query).await.unwrap();
    assert_eq!((page.items.len(), page.total_matches), (1, 3));
    assert!(page.has_more);
    assert_eq!(page.totals.unwrap().groups[0].sum.to_string(), "321");
    let listed = items::list(db, owner, drawer, &query.filter).await.unwrap();
    assert!(listed.has_more);

    let foreign = home.foreign_folder().await;
    for id in [foreign.as_str(), "unknown"] {
        for folder in [direct(id.to_owned()), subtree(id.to_owned())] {
            let query = ItemQuery {
                filter: in_folder(folder),
                ..ItemQuery::default()
            };
            let listed = items::list(db, owner, drawer, &query.filter).await;
            assert_eq!(refused(listed), NO_FOLDER);
            let found = query::in_drawer(db, owner, drawer, &query).await;
            assert_eq!(refused(found), NO_FOLDER);
        }
    }
}

#[tokio::test]
async fn a_search_in_all_drawers_has_no_folders() {
    let home = Home::new(Private).await;
    let cars = home.folder(None, "Cars").await;
    let (root, direct) = (FolderFilter::Root, FolderFilter::Direct(cars.clone()));
    for folder in [root, direct, FolderFilter::Subtree(cars)] {
        let query = ItemQuery {
            filter: in_folder(folder),
            ..ItemQuery::default()
        };
        let found = search::items(home.db(), &home.family.owner, &query).await;
        assert_eq!(
            refused(found),
            "Filtering by folder needs a `drawer_id`: each drawer has its own folders."
        );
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
    let (db, owner) = (home.db(), &home.family.owner);
    let cars = home.folder(None, "Cars").await;
    let token = session::create(db, &owner.user.id, None).await;
    let token = token.unwrap().unwrap().expose().to_owned();
    let upload = async |storage: &Storage, folder: &str| {
        let batch = ["one.pdf", "two.pdf"].map(|name| NewFile::new(name, "content".into()));
        let (session, drawer) = (Some(&*token), &home.drawer);
        let (folder, batch) = (Some(folder), batch.into());
        files::upload_to_new_items(db, storage, owner, session, drawer, folder, batch).await
    };

    let storage = Storage::in_memory();
    upload(&storage, &cars).await.unwrap();
    let filter = in_folder(FolderFilter::Direct(cars.clone()));
    let added = items::list(db, owner, &home.drawer, &filter).await;
    let added = added.unwrap().items;
    assert_eq!(places(&added), [(Some(&*cars), 1); 2]);
    assert_eq!(stored(&storage), 2);

    let foreign = home.foreign_folder().await;
    for folder in [foreign.as_str(), "unknown"] {
        let error = upload(&storage, folder).await.unwrap_err();
        assert!(error.to_string().ends_with(NO_FOLDER), "{error}");
    }
    assert_eq!(stored(&storage), 2);

    // The item made for the file goes too.
    let error = upload(&unreachable_storage(), &cars).await.unwrap_err();
    assert!(matches!(error, FileError::StorageUnavailable), "{error:?}");
    assert_eq!(home.item_count().await, 2);
}

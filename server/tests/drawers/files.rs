use std::sync::{Arc, Mutex};

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode},
};
use mydrawers::{
    auth::session,
    config::{S3Config, StorageConfig},
    drawers::{
        FileError,
        files::{self, NewFile, Via},
        items,
        model::{
            Actor, ItemFilter,
            Visibility::{Private, Shared},
        },
        trash,
    },
    secret::Secret,
    storage::Storage,
};
use tokio::net::TcpListener;

use crate::{
    add,
    common::{
        drawers::{share_with, stored},
        family::Family,
    },
    drawer, refusal, titled,
};

const BROKEN: StatusCode = StatusCode::INTERNAL_SERVER_ERROR;

fn file(name: &str) -> NewFile {
    NewFile::new(name, "content".into())
}

fn outcome<T>(result: Result<T, FileError>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(FileError::StorageUnavailable) => "unavailable",
        Err(FileError::TooLarge) => "too large",
        Err(FileError::Other(error)) => refusal(error),
    }
}

/// The token of a new session.
async fn sign_in(family: &Family, actor: &Actor) -> String {
    let token = session::create(family.db(), &actor.user.id, None).await;
    token.unwrap().unwrap().expose().to_owned()
}

/// A shared drawer with one item, and another member who is signed in and adds files there.
pub struct Shelf {
    pub family: Family,
    pub drawer: String,
    pub item: String,
    session: Option<String>,
}

impl Shelf {
    pub async fn new() -> Self {
        let family = Family::new().await;
        let drawer = drawer(&family, &family.owner, Shared).await.id;
        let item = add(&family, &family.owner, &drawer, titled("Ion")).await.id;
        let session = Some(sign_in(&family, &family.member).await);
        Self {
            family,
            drawer,
            item,
            session,
        }
    }

    pub async fn upload(&self, storage: &Storage, file: NewFile) -> &'static str {
        let (db, member) = (self.family.db(), &self.family.member);
        let (via, drawer) = (Via::Browser(self.session.as_deref()), &self.drawer);
        outcome(files::upload(db, storage, member, via, drawer, &self.item, file).await)
    }

    pub async fn upload_batch(&self, storage: &Storage, batch: Vec<NewFile>) -> &'static str {
        let (db, member) = (self.family.db(), &self.family.member);
        let (session, drawer) = (self.session.as_deref(), &self.drawer);
        outcome(files::upload_to_new_items(db, storage, member, session, drawer, None, batch).await)
    }

    /// How many files are written down, how many of them have their content stored, and how many
    /// items there are.
    pub async fn known(&self) -> [i64; 3] {
        let app = &self.family.app;
        [
            app.number("SELECT COUNT(*) FROM drawer_files").await,
            app.number("SELECT COUNT(stored_at) FROM drawer_files")
                .await,
            app.number("SELECT COUNT(*) FROM drawer_items").await,
        ]
    }
}

pub type Requests = Arc<Mutex<Vec<(Method, String)>>>;

/// An S3 server that runs `sql` while it receives a file, and always answers with `status`. Also
/// returns what it was asked.
pub async fn server(family: &Family, sql: &'static str, status: StatusCode) -> (Storage, Requests) {
    let requests = Requests::default();
    let (db, seen) = (family.db().clone(), requests.clone());
    let answer = async move |request: Request<Body>| {
        let (method, path) = (request.method().clone(), request.uri().path().to_owned());
        if method == Method::PUT {
            sqlx::query(sql).execute(&db).await.unwrap();
        }
        seen.lock().unwrap().push((method, path));
        status
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().fallback(answer);
    tokio::spawn(async { axum::serve(listener, router).await });
    let s3 = S3Config {
        endpoint: endpoint.parse().unwrap(),
        bucket: "bucket".to_owned(),
        region: "us-east-1".to_owned(),
        access_key_id: "id".to_owned(),
        secret_access_key: Secret::new("secret".to_owned()),
    };
    let config = StorageConfig { s3, quota_gb: 2 };
    (Storage::s3(config).unwrap(), requests)
}

#[tokio::test]
async fn a_file_that_was_not_stored_is_swept_later() {
    let shelf = Shelf::new().await;
    let (db, member) = (shelf.family.db(), &shelf.family.member);
    let (broken, _) = server(&shelf.family, "SELECT 1", BROKEN).await;
    let refused = shelf.upload(&broken, file("Ion.epub")).await;
    assert_eq!(refused, "unavailable");
    assert_eq!(shelf.known().await, [1, 0, 1]);
    let listed = files::list_for_item(db, member, &shelf.item).await;
    assert!(listed.unwrap().is_empty());

    // It could still be on its way.
    let storage = Storage::in_memory();
    assert_eq!(files::sweep(db, &storage).await, 0);
    let age = "UPDATE drawer_files SET created_at = created_at - 3601";
    shelf.family.app.execute(age).await;
    assert_eq!(files::sweep(db, &storage).await, 1);
    assert_eq!(files::sweep(db, &storage).await, 0);
    assert_eq!(shelf.known().await, [0, 0, 1]);

    // In a batch, the item goes too.
    let refused = shelf.upload_batch(&broken, vec![file("Ion.epub")]).await;
    assert_eq!(refused, "unavailable");
    assert_eq!(shelf.known().await, [1, 0, 1]);
}

#[tokio::test]
async fn files_that_were_not_stored_count_only_for_a_short_time() {
    let shelf = Shelf::new().await;
    let (broken, _) = server(&shelf.family, "SELECT 1", BROKEN).await;
    let storage = Storage::in_memory();
    for _ in 0..10 {
        assert_eq!(shelf.upload(&broken, file("x")).await, "unavailable");
    }
    let fill = "UPDATE drawer_files SET size_bytes = 214748365";
    let age = "UPDATE drawer_files SET created_at = created_at - 121";
    // The item has too many files, and a new one has no more place.
    for (sql, expected) in [(fill, "invalid"), (age, "ok")] {
        shelf.family.app.execute(sql).await;
        assert_eq!(shelf.upload(&storage, file("x")).await, expected);
        let added = shelf.upload_batch(&storage, vec![file("x")]).await;
        assert_eq!(added, expected);
    }
    assert_eq!(shelf.known().await, [12, 2, 2]);
}

#[tokio::test]
async fn nothing_is_written_without_a_session() {
    let mut shelf = Shelf::new().await;
    let family = &shelf.family;
    let ended = sign_in(family, &family.member).await;
    session::delete(family.db(), &ended).await.unwrap();
    let of_another = sign_in(family, &family.owner).await;
    let storage = Storage::in_memory();
    for session in [None, Some(ended), Some(of_another)] {
        shelf.session = session;
        assert_eq!(shelf.upload(&storage, file("x")).await, "forbidden");
        let refused = shelf.upload_batch(&storage, vec![file("x")]).await;
        assert_eq!(refused, "forbidden");
    }
    assert_eq!((shelf.known().await, stored(&storage)), ([0, 0, 1], 0));
}

#[tokio::test]
async fn what_changes_while_the_file_is_stored_is_respected() {
    let disable = "UPDATE users SET disabled_at = 1 WHERE name = 'Ion'";
    let take_out = "DELETE FROM drawer_members";
    for (sql, reason) in [
        (disable, "forbidden"),
        ("DELETE FROM sessions", "forbidden"),
        ("UPDATE drawers SET visibility = 'private'", "not found"),
        (take_out, "not found"),
        ("DELETE FROM drawer_items", "not found"),
        ("DELETE FROM drawers", "not found"),
        ("UPDATE drawer_items SET trashed_at = 1", "not found"),
        ("UPDATE drawers SET trashed_at = 1", "not found"),
    ] {
        for in_batch in [false, true] {
            let shelf = Shelf::new().await;
            let app = &shelf.family.app;
            if sql == take_out {
                share_with(&shelf.family, &shelf.drawer, &[&shelf.family.member]).await;
            }
            let (storage, requests) = server(&shelf.family, sql, StatusCode::OK).await;
            let batch = vec![file("Emma.epub"), file("Persuasion.epub")];
            let refused = match in_batch {
                true => shelf.upload_batch(&storage, batch).await,
                false => shelf.upload(&storage, file("x")).await,
            };
            assert_eq!(refused, reason, "{sql}");
            // The batch stops at its first file and leaves no empty item, except in the trash.
            let [files, ready, _] = shelf.known().await;
            assert_eq!((files, ready), (1, 0), "{sql}");
            let new = app.number("SELECT COUNT(*) FROM drawer_items WHERE title != 'Ion'");
            let in_trash = in_batch && sql.contains("trashed_at");
            assert_eq!(new.await, i64::from(in_trash), "{sql}");
            // Another request must not sweep it while it could still be on its way.
            let swept = files::sweep(shelf.family.db(), &Storage::in_memory()).await;
            assert_eq!(swept, 0, "{sql}");

            let requests = requests.lock().unwrap();
            let [(Method::PUT, added), (Method::DELETE, deleted)] = &requests[..] else {
                panic!("{sql}: {requests:?}");
            };
            assert!(added.starts_with("/bucket/files/"), "{added}");
            assert_eq!(added, deleted, "{sql}");
        }
    }
}

#[tokio::test]
async fn a_failed_batch_keeps_an_item_that_is_already_used() {
    for sql in [
        "UPDATE drawer_items SET version = 2",
        // Of the same user, stored.
        "INSERT INTO drawer_files (id, item_id, name, size_bytes, uploaded_by, created_at, stored_at)
         SELECT 'other', drawer_items.id, 'x', 1, users.id, 1, 1
         FROM drawer_items JOIN users ON users.name = 'Ion' WHERE title = 'Emma'",
        // Of another member, still on its way.
        "INSERT INTO drawer_files (id, item_id, name, size_bytes, uploaded_by, created_at)
         SELECT 'other', drawer_items.id, 'x', 1, owner_id, 1
         FROM drawer_items JOIN drawers ON drawers.id = drawer_id WHERE title = 'Emma'",
        "INSERT INTO drawer_comments (id, item_id, actor_type, actor_id, actor_label, text, created_at)
         SELECT 'comment', drawer_items.id, 'user', owner_id, 'Ana', 'x', 1
         FROM drawer_items JOIN drawers ON drawers.id = drawer_id WHERE title = 'Emma'",
    ] {
        let shelf = Shelf::new().await;
        let (broken, _) = server(&shelf.family, sql, BROKEN).await;
        let refused = shelf.upload_batch(&broken, vec![file("Emma.epub")]).await;
        assert_eq!(refused, "unavailable", "{sql}");
        assert_eq!(shelf.known().await[2], 2, "{sql}");
    }
}

#[tokio::test]
async fn files_that_the_storage_refuses_to_delete_stay_for_later() {
    let mut shelf = Shelf::new().await;
    let storage = Storage::in_memory();
    assert_eq!(shelf.upload(&storage, file("Ion.epub")).await, "ok");
    // The first drawer keeps its item and its file.
    let (db, owner) = (shelf.family.db(), &shelf.family.owner);
    shelf.drawer = drawer(&shelf.family, owner, Shared).await.id;
    let batch = vec![file("Emma.epub"), file("Persuasion.epub")];
    assert_eq!(shelf.upload_batch(&storage, batch).await, "ok");
    trash::put_drawer(db, owner, &shelf.drawer).await.unwrap();
    trash::purge_drawer(db, owner, &shelf.drawer).await.unwrap();
    assert_eq!(shelf.known().await, [3, 3, 1]);

    let (broken, requests) = server(&shelf.family, "SELECT 1", BROKEN).await;
    let asked = || requests.lock().unwrap().len();
    assert_eq!(files::sweep(db, &broken).await, 0);
    // The first refusal does not stop it.
    assert_eq!(asked(), 2);
    files::sweep_all(db, Some(&broken)).await;
    assert_eq!(asked(), 4);
    assert_eq!(shelf.known().await, [3, 3, 1]);

    files::sweep_briefly(db, Some(&storage)).await;
    assert_eq!((shelf.known().await, stored(&storage)), ([1, 1, 1], 1));
}

#[tokio::test]
async fn files_have_limits() {
    let mut shelf = Shelf::new().await;
    let storage = Storage::in_memory();
    let largest = 25 * 1024 * 1024;
    let sized = |size| NewFile::new("x", vec![0; size].into());
    let refused = shelf.upload(&storage, sized(largest + 1)).await;
    assert_eq!(refused, "too large");
    assert_eq!(shelf.upload(&storage, sized(largest)).await, "ok");
    for _ in 0..9 {
        assert_eq!(shelf.upload(&storage, file("x")).await, "ok");
    }
    assert_eq!(shelf.upload(&storage, file("x")).await, "invalid");
    for size in [0, 21] {
        let batch = (0..size).map(|_| file("x")).collect();
        let refused = shelf.upload_batch(&storage, batch).await;
        assert_eq!(refused, "invalid", "{size}");
    }
    assert_eq!((shelf.known().await, stored(&storage)), ([10, 10, 1], 10));

    // The files count for the owner of the drawer, whoever adds them.
    let fill = "UPDATE drawer_files SET size_bytes = 214748364";
    shelf.family.app.execute(fill).await;
    let batch = || vec![file("Emma.epub"), file("Persuasion.epub")];
    // 8 bytes are left, and each file has 7.
    assert_eq!(shelf.upload_batch(&storage, batch()).await, "invalid");
    let titles = "SELECT COUNT(*) FROM drawer_items WHERE title = 'Emma'";
    assert_eq!(shelf.family.app.number(titles).await, 1);
    assert_eq!(shelf.known().await, [11, 11, 2]);
    let own = drawer(&shelf.family, &shelf.family.member, Private).await;
    shelf.drawer = own.id;
    assert_eq!(shelf.upload_batch(&storage, batch()).await, "ok");
}

#[tokio::test]
async fn the_owner_of_the_drawer_has_the_quota_of_the_server() {
    let shelf = Shelf::new().await;
    let (db, member) = (shelf.family.db(), &shelf.family.member);
    let storage = Storage {
        quota_gb: 3,
        ..Storage::in_memory()
    };
    assert_eq!(shelf.upload(&storage, file("x")).await, "ok");

    // The member adds 7 bytes where the owner has only 6 left.
    let fill = "UPDATE drawer_files SET size_bytes = 3221225472 - 6";
    shelf.family.app.execute(fill).await;
    let (via, drawer) = (Via::Browser(shelf.session.as_deref()), &shelf.drawer);
    let refused = files::upload(db, &storage, member, via, drawer, &shelf.item, file("x"));
    assert_eq!(
        refused.await.unwrap_err().to_string(),
        "The files in all drawers of a user can have at most 3 GB together, with those in the \
         trash."
    );
    let batch = || vec![file("x")];
    let app = &shelf.family.app;
    app.execute("UPDATE drawer_items SET trashed_at = 1").await;
    assert_eq!(shelf.upload_batch(&storage, batch()).await, "invalid");
    app.execute("UPDATE drawer_items SET trashed_at = NULL")
        .await;

    let fill = "UPDATE drawer_files SET size_bytes = 3221225472 - 14";
    shelf.family.app.execute(fill).await;
    assert_eq!(shelf.upload(&storage, file("x")).await, "ok");
    assert_eq!(shelf.upload_batch(&storage, batch()).await, "ok");
    assert_eq!(shelf.upload(&storage, file("x")).await, "invalid");
}

#[tokio::test]
async fn names_become_titles() {
    let shelf = Shelf::new().await;
    let long = format!("{}.pdf", "x".repeat(210));
    let (names, mut titles): (Vec<_>, Vec<_>) = [
        ("Dune - Frank Herbert.epub", "Dune - Frank Herbert"),
        ("C:\\Books\\../Cină.tar.gz", "Cină.tar"),
        ("No extension", "No extension"),
        ("a\r\n\0b.txt", "ab"),
        (".epub", "Untitled"),
        (" . ", "Untitled"),
        ("folder/", "file"),
        (&long, &long[..200]),
    ]
    .into_iter()
    .unzip();
    let batch = names.into_iter().map(file).collect();
    let added = shelf.upload_batch(&Storage::in_memory(), batch).await;
    assert_eq!(added, "ok");

    let (db, member) = (shelf.family.db(), &shelf.family.member);
    let page = items::list(db, member, &shelf.drawer, &ItemFilter::default()).await;
    let items = page.unwrap().items.into_iter();
    let mut found: Vec<_> = items.map(|item| item.content.title).collect();
    titles.push("Ion");
    titles.sort();
    found.sort();
    assert_eq!(found, titles);
}

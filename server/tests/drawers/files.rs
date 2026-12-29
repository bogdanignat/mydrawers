use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

use axum::{Router, http::StatusCode, routing::put};
use mydrawers::{
    auth::session,
    config::S3Config,
    drawers::{
        FileError,
        files::{self, NewFile},
        items,
        model::{
            Actor,
            Visibility::{Private, Shared},
        },
        service,
    },
    secret::Secret,
    storage::Storage,
};
use sqlx::SqlitePool;
use tokio::net::TcpListener;

use crate::{add, common::family::Family, drawer, refusal, titled};

/// Enough for its type to be recognized.
pub const PNG: &[u8] = b"\x89PNG\r\n\x1A\n and the rest";

fn file(name: &str) -> NewFile {
    NewFile::new(name, "content".into())
}

fn outcome(result: Result<(), FileError>) -> &'static str {
    match result {
        Ok(()) => "ok",
        Err(FileError::StorageUnavailable) => "unavailable",
        Err(FileError::TooLarge) => "too large",
        Err(FileError::Other(error)) => refusal(error),
    }
}

/// The token of a new session.
pub async fn sign_in(family: &Family, actor: &Actor) -> String {
    let token = session::create(family.db(), &actor.user.id, None).await;
    token.unwrap().unwrap().expose().to_owned()
}

pub fn stored(storage: &Storage) -> usize {
    let Storage::Memory(files) = storage else {
        panic!("not in memory");
    };
    files.lock().unwrap().len()
}

/// How many files are written down, and how many of them have their content stored.
async fn known(family: &Family) -> [i64; 2] {
    let all = family.app.number("SELECT COUNT(*) FROM drawer_files");
    let ready = family
        .app
        .number("SELECT COUNT(stored_at) FROM drawer_files");
    [all.await, ready.await]
}

/// An S3 server that runs `sql` while it receives a file, and always answers with `status`. Also
/// returns how many files it was asked to delete.
async fn server(
    db: &SqlitePool,
    sql: &'static str,
    status: StatusCode,
) -> (Storage, Arc<AtomicUsize>) {
    let deleted = Arc::new(AtomicUsize::new(0));
    let (db, counter) = (db.clone(), deleted.clone());
    let receive = async move || {
        sqlx::query(sql).execute(&db).await.unwrap();
        status
    };
    let delete = async move || {
        counter.fetch_add(1, SeqCst);
        status
    };
    let routes = Router::new().route("/bucket/files/{id}", put(receive).delete(delete));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async { axum::serve(listener, routes).await });
    let config = S3Config {
        endpoint: endpoint.parse().unwrap(),
        bucket: "bucket".to_owned(),
        region: "us-east-1".to_owned(),
        access_key_id: "id".to_owned(),
        secret_access_key: Secret::new("secret".to_owned()),
    };
    (Storage::s3(config).unwrap(), deleted)
}

#[tokio::test]
async fn a_file_that_was_not_stored_is_swept_later() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let token = sign_in(&family, owner).await;
    let session = Some(&*token);
    let id = drawer(&family, owner, Private).await.id;
    let item = add(&family, owner, &id, titled("Ion")).await.id;
    let (broken, _) = server(db, "SELECT 1", StatusCode::INTERNAL_SERVER_ERROR).await;
    let refused = files::upload(db, &broken, owner, session, &id, &item, file("Ion.epub")).await;
    assert_eq!(outcome(refused), "unavailable");
    assert_eq!(known(&family).await, [1, 0]);
    let listed = files::list_for_item(db, owner, &item).await.unwrap();
    assert!(listed.is_empty());

    // It could still be on its way.
    let storage = Storage::in_memory();
    assert_eq!(files::sweep(db, &storage).await, 0);
    let age = "UPDATE drawer_files SET created_at = created_at - 3601";
    family.app.execute(age).await;
    assert_eq!(files::sweep(db, &storage).await, 1);
    assert_eq!(files::sweep(db, &storage).await, 0);
    assert_eq!(known(&family).await, [0, 0]);

    // In a batch, the item goes too.
    let batch = vec![file("Ion.epub")];
    let refused = files::upload_to_new_items(db, &broken, owner, session, &id, batch).await;
    assert_eq!(outcome(refused), "unavailable");
    let items = family.app.number("SELECT COUNT(*) FROM drawer_items").await;
    assert_eq!(items, 1);
}

#[tokio::test]
async fn files_that_were_not_stored_count_only_for_a_short_time() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let token = sign_in(&family, owner).await;
    let id = drawer(&family, owner, Private).await.id;
    let item = add(&family, owner, &id, titled("Ion")).await.id;
    let other = add(&family, owner, &id, titled("Emma")).await.id;
    let (broken, _) = server(db, "SELECT 1", StatusCode::INTERNAL_SERVER_ERROR).await;
    let storage = Storage::in_memory();
    let upload = async |storage, item| {
        let uploaded = files::upload(db, storage, owner, Some(&token), &id, item, file("x"));
        outcome(uploaded.await)
    };
    for _ in 0..10 {
        assert_eq!(upload(&broken, &item).await, "unavailable");
    }
    let fill = "UPDATE drawer_files SET size_bytes = 214748365";
    family.app.execute(fill).await;
    // One has too many files, and the other one has no more place.
    assert_eq!(upload(&storage, &item).await, "invalid");
    assert_eq!(upload(&storage, &other).await, "invalid");

    let age = "UPDATE drawer_files SET created_at = created_at - 121";
    family.app.execute(age).await;
    assert_eq!(upload(&storage, &item).await, "ok");
    assert_eq!(upload(&storage, &other).await, "ok");
    assert_eq!(known(&family).await, [12, 2]);
}

#[tokio::test]
async fn nothing_is_written_without_a_session() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Private).await.id;
    let item = add(&family, owner, &id, titled("Ion")).await.id;
    let ended = sign_in(&family, owner).await;
    session::delete(db, &ended).await.unwrap();
    let of_another = sign_in(&family, &family.member).await;
    let storage = Storage::in_memory();
    for session in [None, Some(&*ended), Some(&*of_another)] {
        let refused = files::upload(db, &storage, owner, session, &id, &item, file("x")).await;
        assert_eq!(outcome(refused), "forbidden");
        let batch = vec![file("x")];
        let refused = files::upload_to_new_items(db, &storage, owner, session, &id, batch).await;
        assert_eq!(outcome(refused), "forbidden");
    }
    assert_eq!((known(&family).await, stored(&storage)), ([0, 0], 0));
    let items = family.app.number("SELECT COUNT(*) FROM drawer_items").await;
    assert_eq!(items, 1);
}

#[tokio::test]
async fn what_changes_while_the_file_is_stored_is_respected() {
    for (sql, reason) in [
        (
            "UPDATE users SET disabled_at = 1 WHERE name = 'Ion'",
            "forbidden",
        ),
        ("DELETE FROM sessions", "forbidden"),
        ("UPDATE drawers SET visibility = 'private'", "not found"),
        ("DELETE FROM drawer_items", "not found"),
        ("DELETE FROM drawers", "not found"),
    ] {
        let family = Family::new().await;
        let id = drawer(&family, &family.owner, Shared).await.id;
        let item = add(&family, &family.owner, &id, titled("Ion")).await.id;
        let (storage, deleted) = server(family.db(), sql, StatusCode::OK).await;
        let (db, member) = (family.db(), &family.member);
        let token = sign_in(&family, member).await;
        let session = Some(&*token);
        let refused = files::upload(db, &storage, member, session, &id, &item, file("x")).await;
        assert_eq!(outcome(refused), reason, "{sql}");
        assert_eq!(deleted.load(SeqCst), 1, "{sql}");
        assert_eq!(known(&family).await, [1, 0], "{sql}");
        // Another request must not sweep it while it could still be on its way.
        assert_eq!(files::sweep(db, &Storage::in_memory()).await, 0, "{sql}");
    }
}

#[tokio::test]
async fn an_interrupted_batch_leaves_no_empty_item() {
    for (sql, reason) in [
        (
            "UPDATE users SET disabled_at = 1 WHERE name = 'Ion'",
            "forbidden",
        ),
        ("DELETE FROM sessions", "forbidden"),
        ("UPDATE drawers SET visibility = 'private'", "not found"),
    ] {
        let family = Family::new().await;
        let id = drawer(&family, &family.owner, Shared).await.id;
        let (storage, deleted) = server(family.db(), sql, StatusCode::OK).await;
        let (db, member) = (family.db(), &family.member);
        let token = sign_in(&family, member).await;
        let batch = vec![file("Emma.epub"), file("Persuasion.epub")];
        let refused =
            files::upload_to_new_items(db, &storage, member, Some(&token), &id, batch).await;
        assert_eq!(outcome(refused), reason, "{sql}");
        assert_eq!(deleted.load(SeqCst), 1, "{sql}");
        assert_eq!(known(&family).await, [1, 0], "{sql}");
        let items = family.app.number("SELECT COUNT(*) FROM drawer_items").await;
        assert_eq!(items, 0, "{sql}");
    }
}

#[tokio::test]
async fn a_failed_batch_keeps_an_item_that_is_already_used() {
    for sql in [
        "UPDATE drawer_items SET version = 2",
        // Of the same user, stored.
        "INSERT INTO drawer_files (id, item_id, name, size_bytes, uploaded_by, created_at, stored_at)
         SELECT 'other', drawer_items.id, 'x', 1, owner_id, 1, 1
         FROM drawer_items JOIN drawers ON drawers.id = drawer_id",
        // Of another member, still on its way.
        "INSERT INTO drawer_files (id, item_id, name, size_bytes, uploaded_by, created_at)
         SELECT 'other', drawer_items.id, 'x', 1, users.id, 1
         FROM drawer_items JOIN users ON users.name = 'Ion'",
    ] {
        let family = Family::new().await;
        let (db, owner) = (family.db(), &family.owner);
        let token = sign_in(&family, owner).await;
        let id = drawer(&family, owner, Shared).await.id;
        let (broken, _) = server(db, sql, StatusCode::INTERNAL_SERVER_ERROR).await;
        let batch = vec![file("Emma.epub")];
        let refused = files::upload_to_new_items(db, &broken, owner, Some(&token), &id, batch);
        assert_eq!(outcome(refused.await), "unavailable", "{sql}");
        let items = family.app.number("SELECT COUNT(*) FROM drawer_items").await;
        assert_eq!(items, 1, "{sql}");
    }
}

#[tokio::test]
async fn files_that_the_storage_refuses_to_delete_stay_for_later() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let token = sign_in(&family, owner).await;
    let id = drawer(&family, owner, Private).await.id;
    let storage = Storage::in_memory();
    let batch = vec![file("Emma.epub"), file("Persuasion.epub")];
    let added = files::upload_to_new_items(db, &storage, owner, Some(&token), &id, batch).await;
    assert_eq!(outcome(added), "ok");
    service::delete(db, owner, &id).await.unwrap();

    let (broken, asked) = server(db, "SELECT 1", StatusCode::INTERNAL_SERVER_ERROR).await;
    assert_eq!(files::sweep(db, &broken).await, 0);
    // The first refusal does not stop it.
    assert_eq!(asked.load(SeqCst), 2);
    files::sweep_all(db, Some(&broken)).await;
    assert_eq!(asked.load(SeqCst), 4);
    assert_eq!(known(&family).await, [2, 2]);

    files::sweep_briefly(db, Some(&storage)).await;
    assert_eq!((known(&family).await, stored(&storage)), ([0, 0], 0));
}

#[tokio::test]
async fn files_have_limits() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let owner_token = sign_in(&family, owner).await;
    let token = sign_in(&family, member).await;
    let session = Some(&*token);
    let id = drawer(&family, owner, Shared).await.id;
    let item = add(&family, owner, &id, titled("Ion")).await.id;
    let storage = Storage::in_memory();
    let upload = async |file| {
        let uploaded = files::upload(db, &storage, member, session, &id, &item, file);
        outcome(uploaded.await)
    };
    let largest = 25 * 1024 * 1024;
    let sized = |size| NewFile::new("x", vec![0; size].into());
    assert_eq!(upload(sized(largest + 1)).await, "too large");
    assert_eq!(upload(sized(largest)).await, "ok");
    for _ in 0..9 {
        assert_eq!(upload(file("x")).await, "ok");
    }
    assert_eq!(upload(file("x")).await, "invalid");
    assert_eq!((known(&family).await, stored(&storage)), ([10, 10], 10));

    for size in [0, 21] {
        let batch = (0..size).map(|_| file("x")).collect();
        let session = Some(&*owner_token);
        let refused = files::upload_to_new_items(db, &storage, owner, session, &id, batch).await;
        assert_eq!(outcome(refused), "invalid", "{size}");
    }

    // The files count for the owner of the drawer, whoever adds them.
    let fill = "UPDATE drawer_files SET size_bytes = 214748364";
    family.app.execute(fill).await;
    let batch = || vec![file("Emma.epub"), file("Persuasion.epub")];
    let refused = files::upload_to_new_items(db, &storage, member, session, &id, batch()).await;
    // 8 bytes are left, and each file has 7.
    assert_eq!(outcome(refused), "invalid");
    let titles = "SELECT COUNT(*) FROM drawer_items WHERE title = 'Emma'";
    assert_eq!(family.app.number(titles).await, 1);
    let all = family.app.number("SELECT COUNT(*) FROM drawer_items").await;
    assert_eq!(all, 2);
    let own = drawer(&family, &family.member, Private).await.id;
    let added = files::upload_to_new_items(db, &storage, member, session, &own, batch()).await;
    assert_eq!(outcome(added), "ok");
}

#[tokio::test]
async fn names_become_titles() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let token = sign_in(&family, owner).await;
    let session = Some(&*token);
    let long = format!("{}.pdf", "x".repeat(210));
    for (name, title) in [
        ("Dune - Frank Herbert.epub", "Dune - Frank Herbert"),
        ("C:\\Books\\../Cină.tar.gz", "Cină.tar"),
        ("No extension", "No extension"),
        ("a\r\n\0b.txt", "ab"),
        (".epub", "Untitled"),
        (" . ", "Untitled"),
        ("folder/", "file"),
        (&long, &long[..200]),
    ] {
        let id = drawer(&family, owner, Private).await.id;
        let batch = vec![file(name)];
        let storage = Storage::in_memory();
        let added = files::upload_to_new_items(db, &storage, owner, session, &id, batch).await;
        assert_eq!(outcome(added), "ok", "{name}");
        let page = items::list(db, owner, &id, &Default::default()).await;
        assert_eq!(page.unwrap().items[0].content.title, title, "{name}");
    }
}

mod common;

use std::{path::Path, time::Duration};

use common::{TestApp, log::Log};
use mydrawers::{
    db,
    repo::users::{self, Role},
};
use sqlx::{Connection, SqliteConnection, SqlitePool, sqlite::SqliteConnectOptions};

async fn pragma(db: &SqlitePool, sql: &'static str) -> String {
    let query = sqlx::query_scalar::<_, String>(sql);
    query.fetch_one(db).await.unwrap()
}

#[tokio::test]
async fn migrates_an_empty_database_and_reopens_it_with_its_data() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.db");

    let first = db::open(&path).await.unwrap();
    assert!(!users::any_exists(&first).await.unwrap());
    users::insert(
        &first,
        "ana@example.com",
        "Ana",
        Role::Admin,
        Some("hash"),
        None,
    )
    .await
    .unwrap();
    db::close(&first, false).await;

    let second = db::open(&path).await.unwrap();
    assert!(users::any_exists(&second).await.unwrap());
}

#[tokio::test]
async fn connections_use_the_expected_settings() {
    let app = TestApp::without_users(&[]).await;
    assert_eq!(pragma(&app.state.db, "PRAGMA journal_mode").await, "wal");
    assert_eq!(app.number("PRAGMA foreign_keys").await, 1);
    assert_eq!(app.number("PRAGMA synchronous").await, 1);
    assert_eq!(app.number("PRAGMA busy_timeout").await, 5000);
}

#[tokio::test]
async fn an_email_has_at_most_one_open_invite() {
    let app = TestApp::new().await;
    let invite = "INSERT INTO invites
        (id, email, role, token_hash, invited_by, expires_at, created_at)
        SELECT hex(randomblob(8)), 'ion@example.com', 'member', randomblob(32), id, 0, 0 FROM users";
    app.execute(invite).await;
    assert!(sqlx::query(invite).execute(&app.state.db).await.is_err());

    app.execute("UPDATE invites SET revoked_at = 0").await;
    app.execute(invite).await;
}

/// The size of the WAL after `close`, while another process keeps the database open.
async fn wal_size_after_close(path: &Path, litestream: bool) -> u64 {
    let db = db::open(path).await.unwrap();
    let url = format!("sqlite://{}", path.display());
    let mut other = SqliteConnection::connect(&url).await.unwrap();
    sqlx::query("SELECT * FROM users")
        .execute(&mut other)
        .await
        .unwrap();

    db::close(&db, litestream).await;
    let wal = path.with_extension("db-wal");
    wal.metadata().unwrap().len()
}

#[tokio::test]
async fn closing_empties_the_wal_unless_litestream_owns_it() {
    let directory = tempfile::tempdir().unwrap();
    let alone = wal_size_after_close(&directory.path().join("alone.db"), false).await;
    assert_eq!(alone, 0);
    let replicated = wal_size_after_close(&directory.path().join("replicated.db"), true).await;
    assert!(replicated > 0);
}

/// Checks the helper of the tests that read the log, such as the one below.
#[test]
fn a_thread_without_a_log_does_not_silence_the_others() {
    let log = Log::start();
    let warn = || tracing::warn!("only once");
    std::thread::spawn(warn).join().unwrap();
    warn();
    assert_eq!(log.text().matches("only once").count(), 1);
}

#[tokio::test]
async fn incomplete_final_checkpoint_is_logged() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.db");
    let log = Log::start();

    let _migrated = db::open(&path).await.unwrap();
    // Closing must not wait for the reader below.
    let options = SqliteConnectOptions::new().filename(&path);
    let options = options.busy_timeout(Duration::ZERO);
    let impatient = SqlitePool::connect_with(options).await.unwrap();
    let url = format!("sqlite://{}", path.display());
    let mut reader = SqliteConnection::connect(&url).await.unwrap();
    let mut reading = reader.begin().await.unwrap();
    sqlx::query("SELECT * FROM users")
        .fetch_all(&mut *reading)
        .await
        .unwrap();

    db::close(&impatient, false).await;
    let log = log.text();
    assert!(log.contains("final checkpoint is incomplete"), "{log}");
}

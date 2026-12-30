mod common;

use std::{
    fs::{self, File},
    io::{Read, Write},
    net::TcpStream,
    path::Path,
    process::{Command, ExitStatus, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use axum::{
    Router,
    http::{StatusCode, Uri},
};
use common::{
    EMAIL, PASSWORD,
    process::{Process, mydrawers, output, start_server},
};
use mydrawers::{
    auth::{mcp_token, password, scopes::Scopes, session},
    db,
    repo::{
        setup_token,
        users::{self, Role},
    },
    secret::token_hash,
};
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};

fn healthcheck_passes(address: &str) -> bool {
    output(&mut mydrawers("healthcheck", address))
        .status
        .success()
}

#[test]
fn stops_cleanly_on_signal_even_with_a_stalled_client() {
    let directory = tempfile::tempdir().unwrap();
    for signal in ["TERM", "INT"] {
        let database = directory.path().join(signal);
        let (mut server, address, _) = start_server(&database);
        assert!(healthcheck_passes(&address));

        let mut stalled = TcpStream::connect(&address).unwrap();
        stalled.write_all(b"GET / HTTP/1.1\r\n").unwrap();

        let kill = format!("kill -{signal} {}", server.0.id());
        assert!(
            Command::new("sh")
                .args(["-c", &kill])
                .status()
                .unwrap()
                .success()
        );
        let asked_to_stop = Instant::now();
        assert_eq!(server.wait().code(), Some(0), "SIG{signal}");
        assert!(asked_to_stop.elapsed() < Duration::from_secs(2));
        assert!(!healthcheck_passes(&address));
    }
}

#[test]
fn refuses_to_start_with_an_unknown_module() {
    let output = output(mydrawers("serve", "127.0.0.1:0").env("MYDRAWERS_MODULES", "notes,lists"));
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown module `lists`"));
}

#[tokio::test]
async fn start_without_users_logs_the_setup_token_once() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let (server, _, log) = start_server(&database);
    drop(server);

    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(log.contains("http://localhost:8080/setup"));
    let token = log.split_whitespace().last().unwrap();
    let db = db::open(&database).await.unwrap();
    let valid = setup_token::matches(&db, token_hash(token)).await;
    assert!(valid.unwrap());
}

#[tokio::test]
async fn start_deletes_the_expired_google_sign_ins() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let db = db::open(&database).await.unwrap();
    let states = "INSERT INTO oauth_states
            (state_hash, browser_hash, pkce_verifier, nonce, redirect_to, expires_at)
        VALUES (x'01', x'00', 'expired', 'nonce', '/', unixepoch() - 1),
               (x'02', x'00', 'in progress', 'nonce', '/', unixepoch() + 600)";
    sqlx::query(states).execute(&db).await.unwrap();
    let _server = start_server(&database);
    let left = sqlx::query_scalar::<_, String>("SELECT pkce_verifier FROM oauth_states");
    assert_eq!(left.fetch_all(&db).await.unwrap(), ["in progress"]);
}

fn reset_password(database: &Path, email: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mydrawers"));
    command
        .args(["admin", "reset-password", "--email", email])
        .env_clear()
        .env("MYDRAWERS_DATABASE_PATH", database);
    output(&mut command)
}

#[tokio::test]
async fn reset_password_works_next_to_the_server_and_ends_all_access() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let db = db::open(&database).await.unwrap();
    let old_hash = password::hash(PASSWORD).await.unwrap();
    let user = users::insert(
        &db,
        EMAIL,
        "Ana",
        Role::Admin,
        Some(&old_hash),
        Some("google-ana"),
    );
    let user = user.await.unwrap();
    let cookie = session::create(&db, &user, None).await.unwrap().unwrap();
    let scopes = Scopes::parse("notes:read").unwrap();
    let token = mcp_token::create(&db, &user, "Laptop", &scopes, None).await;
    let (_, token) = token.unwrap();
    let app = "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
            VALUES ('app', 'dcr', 'App', '[]', 0);
        INSERT INTO oauth_grants (id, user_id, client_id, client_name, scopes, created_at)
            SELECT 'grant', id, 'app', 'App', 'notes:read', 0 FROM users";
    sqlx::raw_sql(app).execute(&db).await.unwrap();
    let attempts = "INSERT INTO login_attempts (email, ip, created_at)
        VALUES ('ana@example.com', '192.0.2.1', 0), ('ion@example.com', '192.0.2.1', 0)";
    sqlx::query(attempts).execute(&db).await.unwrap();
    let (server, address, _) = start_server(&database);

    let output = reset_password(&database, " ANA@example.com");
    assert!(output.status.success(), "{output:?}");
    assert!(healthcheck_passes(&address));
    drop(server);

    let printed = String::from_utf8(output.stdout).unwrap();
    let new_password = printed.strip_suffix('\n').unwrap();
    assert_eq!(new_password.len(), 43);
    let (_, hash) = users::find_password(&db, EMAIL).await.unwrap().unwrap();
    assert!(password::verify(new_password, Some(&hash)).await.unwrap());
    assert!(!password::verify(PASSWORD, Some(&hash)).await.unwrap());

    let signed_in = session::find_user(&db, cookie.expose()).await.unwrap();
    assert!(signed_in.is_none());
    let accepted = mcp_token::authenticate(&db, token.expose()).await.unwrap();
    assert!(accepted.is_none());
    let connected = "SELECT COUNT(*) FROM oauth_grants WHERE revoked_at IS NULL";
    let connected = sqlx::query_scalar::<_, i64>(connected).fetch_one(&db).await;
    assert_eq!(connected.unwrap(), 0);
    let linked = users::find_by_google_sub(&db, "google-ana").await.unwrap();
    assert!(linked.is_none());
    let late_login = session::create(&db, &user, Some(&old_hash)).await.unwrap();
    assert!(late_login.is_none());
    // Only the user's own attempts are forgotten.
    let limited = sqlx::query_scalar::<_, String>("SELECT email FROM login_attempts");
    let limited = limited.fetch_all(&db).await.unwrap();
    assert_eq!(limited, ["ion@example.com"]);
}

#[tokio::test]
async fn reset_password_fails_for_an_unknown_email_or_database() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let missing = reset_password(&database, EMAIL);
    assert!(!missing.status.success() && !database.exists());

    db::open(&database).await.unwrap().close().await;
    let unknown = reset_password(&database, EMAIL);
    assert!(!unknown.status.success());
    assert!(unknown.stdout.is_empty());
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("no user has the email"));
}

/// Returns the exit status and what was written to stderr.
fn backup(database: &Path, output: File) -> (ExitStatus, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mydrawers"));
    command
        .args(["admin", "backup"])
        .env_clear()
        .env("MYDRAWERS_DATABASE_PATH", database)
        .stdout(output)
        .stderr(Stdio::piped());
    let mut process = Process(command.spawn().unwrap());
    let status = process.wait();
    let mut errors = String::new();
    let mut stderr = process.0.stderr.take().unwrap();
    stderr.read_to_string(&mut errors).unwrap();
    if let Ok(mut left) = fs::read_dir(database.with_file_name("backups")) {
        assert!(left.next().is_none());
    }
    (status, errors)
}

#[tokio::test]
async fn backup_writes_a_valid_database_next_to_the_server() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let (_server, address, _) = start_server(&database);
    let db = db::open(&database).await.unwrap();
    let user = users::insert(&db, EMAIL, "Ana", Role::Admin, Some("hash"), None);
    user.await.unwrap();

    // The server makes a copy at the same time, and a killed process left its own unfinished.
    let backups = directory.path().join("backups");
    fs::create_dir(&backups).unwrap();
    fs::write(backups.join("partial.tmp"), "x").unwrap();
    let lock = File::open(&backups).unwrap();
    lock.lock().unwrap();
    let other_copy = Duration::from_millis(300);
    let started = Instant::now();
    thread::spawn(move || {
        thread::sleep(other_copy);
        drop(lock);
    });

    let copy = directory.path().join("copy.db");
    let (status, errors) = backup(&database, File::create(&copy).unwrap());
    assert!(status.success() && errors.is_empty(), "{errors}");
    assert!(started.elapsed() >= other_copy);
    assert!(healthcheck_passes(&address));
    let copy = SqliteConnectOptions::new().filename(&copy).read_only(true);
    let copy = SqlitePool::connect_with(copy).await.unwrap();
    let check = sqlx::query_scalar::<_, String>("PRAGMA integrity_check");
    assert_eq!(check.fetch_all(&copy).await.unwrap(), ["ok"]);
    let emails = sqlx::query_scalar::<_, String>("SELECT email FROM users");
    assert_eq!(emails.fetch_all(&copy).await.unwrap(), [EMAIL]);

    // Every write to it fails, as on a full disk.
    let full = File::options().write(true).open("/dev/full").unwrap();
    let (status, errors) = backup(&database, full);
    assert!(!status.success());
    assert!(errors.contains("cannot write the copy"), "{errors}");
}

#[test]
fn backup_fails_without_a_database() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let output = directory.path().join("copy.db");
    let created = File::create(&output).unwrap();

    let (status, errors) = backup(&database, created);
    assert!(!status.success() && !database.exists());
    assert!(errors.contains("there is no database"), "{errors}");
    assert_eq!(fs::read(&output).unwrap(), b"");
}

/// `endpoint` is the address of the storage, if there is one.
fn admin_file(database: &Path, id: &str, endpoint: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mydrawers"));
    command
        .args(["admin", "file", id])
        .env_clear()
        .env("MYDRAWERS_DATABASE_PATH", database);
    if let Some(endpoint) = endpoint {
        command
            .env("MYDRAWERS_S3_ENDPOINT", endpoint)
            .env("MYDRAWERS_S3_BUCKET", "bucket")
            .env("MYDRAWERS_S3_ACCESS_KEY_ID", "id")
            .env("MYDRAWERS_S3_SECRET_ACCESS_KEY", "secret");
    }
    output(&mut command)
}

// The storage has to answer while the test waits for the command.
#[tokio::test(flavor = "multi_thread")]
async fn admin_file_writes_a_whole_file_or_nothing() {
    const CONTENT: &[u8] = b"\x00\xFF\r\n\x1A not text\n";
    let storage = Router::new().fallback(async |uri: Uri| match uri.path() {
        "/bucket/files/missing" => Err(StatusCode::NOT_FOUND),
        "/bucket/files/refused" => Err(StatusCode::FORBIDDEN),
        _ => Ok(CONTENT),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async { axum::serve(listener, storage).await });

    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let no_database = admin_file(&database, "whole", Some(&endpoint));
    assert!(!no_database.status.success() && no_database.stdout.is_empty());
    assert!(!database.exists());

    let db = db::open(&database).await.unwrap();
    let files = "INSERT INTO drawer_files (id, name, size_bytes, created_at, stored_at)
        VALUES ('whole', 'x', ?1, 1, 1), ('missing', 'x', ?1, 1, 1),
               ('refused', 'x', ?1, 1, 1),
               ('damaged', 'x', ?1 + 1, 1, 1), ('unfinished', 'x', ?1, 1, NULL)";
    let files = sqlx::query(files).bind(CONTENT.len() as i64);
    files.execute(&db).await.unwrap();

    let whole = admin_file(&database, "whole", Some(&endpoint));
    assert!(whole.status.success(), "{whole:?}");
    assert_eq!(whole.stdout, CONTENT);

    for (id, endpoint, reason) in [
        ("unknown", Some(&*endpoint), "no stored file has the id"),
        ("unfinished", Some(&*endpoint), "no stored file has the id"),
        ("missing", Some(&*endpoint), "the storage does not have"),
        ("refused", Some(&*endpoint), "answered with status 403"),
        ("damaged", Some(&*endpoint), "bytes in the storage instead"),
        ("whole", None, "no storage for files is set"),
    ] {
        let refused = admin_file(&database, id, endpoint);
        assert!(!refused.status.success() && refused.stdout.is_empty());
        let errors = String::from_utf8_lossy(&refused.stderr);
        assert!(errors.contains(reason), "{id}: {errors}");
    }
}

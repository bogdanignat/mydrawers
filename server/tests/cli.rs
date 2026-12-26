mod common;

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

use common::{EMAIL, PASSWORD};
use mydrawers::{
    auth::{mcp_token, password, scopes::Scopes, session},
    db,
    repo::{
        setup_token,
        users::{self, Role},
    },
    secret::token_hash,
};

fn mydrawers(argument: &str, bind: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mydrawers"));
    command
        .arg(argument)
        .env_clear()
        .env("MYDRAWERS_BIND", bind);
    command
}

/// Starts the server on a free port and returns it with the address it listens on and what it
/// logged before that.
fn start_server(database: &Path) -> (Child, String, String) {
    let mut server = mydrawers("serve", "127.0.0.1:0")
        .env("MYDRAWERS_DATABASE_PATH", database)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(server.stdout.as_mut().unwrap());
    let mut log = String::new();
    let address = loop {
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        if let Some((_, address)) = line.trim().split_once("listening on ") {
            break address.to_owned();
        }
        // An empty line means that the server has already exited.
        assert_ne!(line, "", "{log}");
        log += &line;
    };
    (server, address, log)
}

fn healthcheck_passes(address: &str) -> bool {
    let output = mydrawers("healthcheck", address).output().unwrap();
    output.status.success()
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

        let kill = format!("kill -{signal} {}", server.id());
        assert!(
            Command::new("sh")
                .args(["-c", &kill])
                .status()
                .unwrap()
                .success()
        );
        let asked_to_stop = Instant::now();
        assert_eq!(server.wait().unwrap().code(), Some(0), "SIG{signal}");
        assert!(asked_to_stop.elapsed() < Duration::from_secs(2));
        assert!(!healthcheck_passes(&address));
    }
}

#[test]
fn refuses_to_start_with_an_unknown_module() {
    let output = mydrawers("serve", "127.0.0.1:0")
        .env("MYDRAWERS_MODULES", "tasks")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown module `tasks`"));
}

#[tokio::test]
async fn start_without_users_logs_the_setup_token_once() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("test.db");
    let (mut server, _, log) = start_server(&database);
    server.kill().unwrap();
    server.wait().unwrap();

    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(log.contains("http://localhost:8080/setup"));
    let token = log.split_whitespace().last().unwrap();
    let db = db::open(&database).await.unwrap();
    let valid = setup_token::matches(&db, token_hash(token)).await;
    assert!(valid.unwrap());
}

fn reset_password(database: &Path, email: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mydrawers"))
        .args(["admin", "reset-password", "--email", email])
        .env_clear()
        .env("MYDRAWERS_DATABASE_PATH", database)
        .output()
        .unwrap()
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
    let scopes = Scopes::default();
    let token = mcp_token::create(&db, &user, "Laptop", &scopes, None).await;
    let (_, token) = token.unwrap();
    let attempts = "INSERT INTO login_attempts (email, ip, created_at)
        VALUES ('ana@example.com', '192.0.2.1', 0), ('ion@example.com', '192.0.2.1', 0)";
    sqlx::query(attempts).execute(&db).await.unwrap();
    let (mut server, address, _) = start_server(&database);

    let output = reset_password(&database, " ANA@example.com");
    assert!(output.status.success(), "{output:?}");
    assert!(healthcheck_passes(&address));
    server.kill().unwrap();
    server.wait().unwrap();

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

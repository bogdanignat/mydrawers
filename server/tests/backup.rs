//! The tool that saves a copy of the database on the server. The command is tested in `cli.rs`.

mod common;

use std::{
    collections::HashSet,
    fs::{self, File},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

use common::{family::Family, mcp::Client};
use mydrawers::notes::model::Visibility::Private;
use rmcp::serde_json::json;
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};

const EVERYTHING: &str = "notes:write tasks:write";
const TOOL: &str = "backup_create";
const BUSY: &str = "A copy is being made right now. Try again in a minute.";

fn backups(family: &Family) -> PathBuf {
    let options = family.db().connect_options();
    options.get_filename().with_file_name("backups")
}

fn names(directory: &Path) -> HashSet<String> {
    let entries = fs::read_dir(directory).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.collect()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn admin_saves_a_private_copy_and_learns_only_its_name() {
    let family = Family::new().await;
    let directory = backups(&family);
    fs::create_dir(&directory).unwrap();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
    let client = Client::new(&family.app, &family.admin, EVERYTHING).await;
    family.note("Diary", "secret text", Private).await;

    let saved = client.ok(TOOL, json!({ "file_name": "../x.db" })).await;
    let name = saved["file_name"].as_str().unwrap();
    let file = directory.join(name);
    let time = saved["created_at"].as_str().unwrap();
    let time = time.replace(['-', ':'], "");
    assert_eq!(name, format!("mydrawers-{time}.db"));
    let size = fs::metadata(&file).unwrap().len();
    // Nothing else, such as a path, a link or the content.
    let expected = json!({
        "file_name": name,
        "size_bytes": size,
        "created_at": saved["created_at"],
    });
    assert_eq!(saved, expected);
    assert_eq!(names(&directory), HashSet::from([name.to_owned()]));
    assert_eq!((mode(&directory), mode(&file)), (0o700, 0o600));

    let options = SqliteConnectOptions::new().filename(&file).read_only(true);
    let copy = SqlitePool::connect_with(options).await.unwrap();
    let check = sqlx::query_scalar::<_, String>("PRAGMA integrity_check");
    assert_eq!(check.fetch_all(&copy).await.unwrap(), ["ok"]);
    let notes = sqlx::query_scalar::<_, String>("SELECT title FROM notes");
    assert_eq!(notes.fetch_all(&copy).await.unwrap(), ["Diary"]);
}

#[tokio::test]
async fn others_neither_see_nor_call_the_tool() {
    let family = Family::new().await;
    for (actor, scopes) in [
        (&family.member, EVERYTHING),
        (&family.admin, "notes:read tasks:read"),
        (&family.admin, "notes:write tasks:read"),
        (&family.admin, "notes:write"),
        (&family.admin, "tasks:write"),
    ] {
        let client = Client::new(&family.app, actor, scopes).await;
        let seen = client.tool_names().await;
        assert!(!seen.contains(&TOOL.to_owned()), "{scopes}");
        let message = client.refused(TOOL, json!({})).await;
        assert!(message.contains("Only an admin"), "{message}");
    }

    // The role is read again for every call.
    let client = Client::new(&family.app, &family.admin, EVERYTHING).await;
    assert!(client.tool_names().await.contains(&TOOL.to_owned()));
    family.app.execute("UPDATE users SET role = 'member'").await;
    assert!(!client.tool_names().await.contains(&TOOL.to_owned()));
    let message = client.refused(TOOL, json!({})).await;
    assert!(message.contains("Only an admin"), "{message}");
    assert!(!backups(&family).exists());
}

#[tokio::test]
async fn clients_know_that_the_tool_deletes_old_copies() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.admin, EVERYTHING).await;
    let response = client.request("tools/list", json!({})).await;
    let mut tools = response["result"]["tools"].as_array().unwrap().iter();
    let tool = tools.find(|tool| tool["name"] == TOOL).unwrap();
    for (hint, expected) in [
        ("readOnlyHint", false),
        ("destructiveHint", true),
        ("idempotentHint", false),
        ("openWorldHint", false),
    ] {
        assert_eq!(tool["annotations"][hint], expected, "{hint}");
    }
}

#[tokio::test]
async fn only_the_oldest_copy_is_deleted() {
    let family = Family::new().await;
    let directory = backups(&family);
    fs::create_dir(&directory).unwrap();
    let copies = (1..=10).map(|day| format!("mydrawers-202601{day:02}T080000Z.db"));
    let copies: Vec<_> = copies.collect();
    // All are older than the copies, by name.
    let others = [
        "keep.db",
        "mydrawers-20250101T080000Z.db.old",
        "mydrawers-20250101T080000.db",
        "mydrawers-20251399T080000Z.db",
        "mydrawers-2025 1 1T080000Z.db",
        "my-mydrawers-20250101T080000Z.db",
    ];
    for name in copies.iter().map(String::as_str).chain(others) {
        fs::write(directory.join(name), "x").unwrap();
    }
    let (link, folder) = (
        "mydrawers-20250102T080000Z.db",
        "mydrawers-20250103T080000Z.db",
    );
    symlink("keep.db", directory.join(link)).unwrap();
    fs::create_dir(directory.join(folder)).unwrap();

    let client = Client::new(&family.app, &family.admin, EVERYTHING).await;
    let saved = client.ok(TOOL, json!({})).await;
    let mut expected: HashSet<_> = copies[1..].iter().cloned().collect();
    expected.extend(others.map(str::to_owned));
    expected.extend([link, folder].map(str::to_owned));
    expected.insert(saved["file_name"].as_str().unwrap().to_owned());
    assert_eq!(names(&directory), expected);
}

#[tokio::test]
async fn unfinished_copy_of_a_killed_process_is_replaced() {
    let family = Family::new().await;
    let directory = backups(&family);
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("partial.tmp"), "x").unwrap();
    let client = Client::new(&family.app, &family.admin, EVERYTHING).await;
    let saved = client.ok(TOOL, json!({})).await;
    let name = saved["file_name"].as_str().unwrap();
    assert_eq!(names(&directory), HashSet::from([name.to_owned()]));
}

#[tokio::test]
async fn call_during_another_copy_is_refused() {
    let family = Family::new().await;
    let directory = backups(&family);
    fs::create_dir(&directory).unwrap();
    let client = Client::new(&family.app, &family.admin, EVERYTHING).await;
    // As the command does, in another process.
    let lock = File::open(&directory).unwrap();
    lock.lock().unwrap();
    assert_eq!(client.refused(TOOL, json!({})).await, BUSY);
    assert!(names(&directory).is_empty());
    drop(lock);
    client.ok(TOOL, json!({})).await;
}

#[tokio::test]
async fn simultaneous_calls_save_different_copies_or_are_refused() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.admin, EVERYTHING).await;
    let call = || client.call(TOOL, json!({}));
    let results = tokio::join!(call(), call(), call());
    let mut saved = HashSet::new();
    for result in [results.0, results.1, results.2] {
        if result["isError"] == true {
            assert_eq!(result["content"][0]["text"], BUSY);
            continue;
        }
        let name = result["structuredContent"]["file_name"].as_str().unwrap();
        assert!(saved.insert(name.to_owned()), "{name}");
    }
    assert!(!saved.is_empty());
    assert_eq!(names(&backups(&family)), saved);
}

mod common;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use common::{TestApp, log::Log};
use mydrawers::{
    db,
    repo::users::{self, Role},
};
use sqlx::{Connection, SqliteConnection, SqlitePool, sqlite::SqliteConnectOptions};
use tempfile::TempDir;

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
async fn tasks_are_added_to_a_database_that_has_notes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.db");
    let options = SqliteConnectOptions::new().filename(&path);
    let old = SqlitePool::connect_with(options.create_if_missing(true)).await;
    let old = old.unwrap();
    sqlx::migrate!().run_to(3, &old).await.unwrap();
    let data = "INSERT INTO users (id, email, name, role, created_at)
            VALUES ('ana', 'ana@example.com', 'Ana', 'admin', 0);
        INSERT INTO notes (id, owner_id, title, content_md, visibility, version, last_actor_type,
                           last_actor_id, last_actor_label, created_at, updated_at)
            VALUES ('note', 'ana', 'Plan', 'text', 'private', 1, 'user', 'ana', 'Ana', 0, 0)";
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    old.close().await;

    let new = db::open(&path).await.unwrap();
    let kept = "SELECT notes.title || users.name || coalesce(users.timezone, '-')
        FROM notes JOIN users ON users.id = notes.owner_id";
    assert_eq!(pragma(&new, kept).await, "PlanAna-");
    let list = "INSERT INTO task_lists (id, owner_id, name, visibility, version, last_actor_type,
                                        last_actor_id, last_actor_label, created_at, updated_at)
        VALUES ('list', 'ana', 'Shopping', 'private', 1, 'mcp', 'ana', 'Assistant', 0, 0)";
    sqlx::query(list).execute(&new).await.unwrap();
}

#[tokio::test]
async fn lists_from_before_kinds_are_todo_lists() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.db");
    let options = SqliteConnectOptions::new().filename(&path);
    let old = SqlitePool::connect_with(options.create_if_missing(true)).await;
    let old = old.unwrap();
    sqlx::migrate!().run_to(6, &old).await.unwrap();
    let data = "INSERT INTO users (id, email, name, role, created_at)
            VALUES ('ana', 'ana@example.com', 'Ana', 'admin', 0);
        INSERT INTO task_lists (id, owner_id, name, visibility, version, last_actor_type,
                                last_actor_id, last_actor_label, created_at, updated_at)
            VALUES ('list', 'ana', 'Shopping', 'private', 1, 'user', 'ana', 'Ana', 0, 0)";
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    old.close().await;

    let new = db::open(&path).await.unwrap();
    let kept = "SELECT name || kind || version FROM task_lists";
    assert_eq!(pragma(&new, kept).await, "Shoppingtodo1");
    let update = async |sql: &'static str| sqlx::query(sql).execute(&new).await;
    let known = update("UPDATE task_lists SET kind = 'checklist'").await;
    assert!(known.is_ok());
    let unknown = update("UPDATE task_lists SET kind = 'other'").await;
    assert!(unknown.is_err());
}

#[tokio::test]
async fn drawers_from_before_members_trash_and_values_stay_as_they_were() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.db");
    let options = SqliteConnectOptions::new().filename(&path);
    let old = SqlitePool::connect_with(options.create_if_missing(true)).await;
    let old = old.unwrap();
    sqlx::migrate!().run_to(9, &old).await.unwrap();
    let data = "INSERT INTO users (id, email, name, role, created_at)
            VALUES ('ana', 'ana@example.com', 'Ana', 'admin', 0),
                   ('ion', 'ion@example.com', 'Ion', 'member', 0);
        INSERT INTO drawers (id, owner_id, name, visibility, view_spec, version, last_actor_type,
                             last_actor_id, last_actor_label, created_at, updated_at)
            SELECT value, 'ana', 'Cars', 'private', '{}', 1, 'user', 'ana', 'Ana', 0, 0
            FROM json_each('[\"first\", \"second\"]');
        INSERT INTO drawer_items (id, drawer_id, title, search_key, version, last_actor_type,
                                  last_actor_id, last_actor_label, created_at, updated_at)
            SELECT 'item of ' || id, id, 'Car', 'car', 1, 'user', 'ana', 'Ana', 0, 0 FROM drawers";
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    old.close().await;

    let new = db::open(&path).await.unwrap();
    let active = "SELECT COUNT(*) || ' ' || (SELECT COUNT(*) FROM drawer_members)
        FROM drawer_items JOIN drawers ON drawers.id = drawer_items.drawer_id
        WHERE visibility = 'private' AND drawers.trashed_at IS NULL
            AND drawer_items.trashed_at IS NULL";
    assert_eq!(pragma(&new, active).await, "2 0");

    let run = async |sql: &'static str| sqlx::query(sql).execute(&new).await;
    for added in [
        "INSERT INTO drawer_members SELECT id, 'ion' FROM drawers",
        "INSERT INTO drawer_series (id, drawer_id, key, label, unit)
            SELECT 'series of ' || id, id, 'odometer', 'Odometer', 'km' FROM drawers",
        "INSERT INTO drawer_values (id, drawer_id, series_id, item_id, measured_at, value)
            SELECT id, id, 'series of ' || id, 'item of ' || id, '2026-01-05', 1 FROM drawers",
    ] {
        run(added).await.unwrap();
    }
    // The series and the item of a value cannot be from different drawers.
    for mixed in [
        "UPDATE drawer_values SET item_id = 'item of second' WHERE id = 'first'",
        "UPDATE drawer_values SET series_id = 'series of second' WHERE id = 'first'",
    ] {
        assert!(run(mixed).await.is_err(), "{mixed}");
    }
    run("DELETE FROM drawers WHERE id = 'second'")
        .await
        .unwrap();
    let left =
        "SELECT (SELECT COUNT(*) FROM drawer_members) || (SELECT COUNT(*) FROM drawer_series)
        || (SELECT COUNT(*) FROM drawer_values)";
    assert_eq!(pragma(&new, left).await, "111");
}

#[tokio::test]
async fn comments_are_added_to_a_database_that_has_a_later_migration() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.db");
    let options = SqliteConnectOptions::new().filename(&path);
    let old = SqlitePool::connect_with(options.create_if_missing(true)).await;
    let old = old.unwrap();
    let all = sqlx::migrate!();
    all.run_to(12, &old).await.unwrap();
    // The next one was written before the one of the comments, so a server can already have it.
    let later = all.iter().find(|migration| migration.version == 14);
    let applied = "INSERT INTO _sqlx_migrations
            (version, description, success, checksum, execution_time)
        VALUES (14, 'drawer upload links', TRUE, ?, 0)";
    sqlx::raw_sql(include_str!("../migrations/014_drawer_upload_links.sql"))
        .execute(&old)
        .await
        .unwrap();
    sqlx::query(applied)
        .bind(&*later.unwrap().checksum)
        .execute(&old)
        .await
        .unwrap();
    let data = "INSERT INTO users (id, email, name, role, created_at)
            VALUES ('ana', 'ana@example.com', 'Ana', 'admin', 0);
        INSERT INTO drawers (id, owner_id, name, visibility, view_spec, version, last_actor_type,
                             last_actor_id, last_actor_label, created_at, updated_at)
            VALUES ('drawer', 'ana', 'Books', 'private', '{}', 1, 'user', 'ana', 'Ana', 0, 0);
        INSERT INTO drawer_items (id, drawer_id, title, search_key, version, last_actor_type,
                                  last_actor_id, last_actor_label, created_at, updated_at)
            VALUES ('item', 'drawer', 'Ion', 'ion', 1, 'user', 'ana', 'Ana', 0, 0)";
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    old.close().await;

    let new = db::open(&path).await.unwrap();
    let run = async |sql: &'static str| sqlx::query(sql).execute(&new).await;
    let comment = "INSERT INTO drawer_comments
            (id, item_id, actor_type, actor_id, actor_label, text, created_at)
        VALUES ('comment', 'item', 'user', 'ana', 'Ana', 'Read it', 0)";
    run(comment).await.unwrap();
    // A comment goes with its item.
    run("DELETE FROM drawer_items WHERE id = 'item'")
        .await
        .unwrap();
    let left = "SELECT COUNT(*) || '' FROM drawer_comments";
    assert_eq!(pragma(&new, left).await, "0");
}

/// A database after this migration, with a private drawer of a user.
async fn with_drawer(version: i64) -> (TempDir, PathBuf, SqlitePool) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.db");
    let options = SqliteConnectOptions::new().filename(&path);
    let old = SqlitePool::connect_with(options.create_if_missing(true)).await;
    let old = old.unwrap();
    sqlx::migrate!().run_to(version, &old).await.unwrap();
    let data = "INSERT INTO users (id, email, name, role, created_at)
            VALUES ('ana', 'ana@example.com', 'Ana', 'admin', 0);
        INSERT INTO drawers (id, owner_id, name, visibility, view_spec, version, last_actor_type,
                             last_actor_id, last_actor_label, created_at, updated_at)
            VALUES ('drawer', 'ana', 'Cars', 'private', '{}', 1, 'user', 'ana', 'Ana', 0, 0)";
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    (directory, path, old)
}

#[tokio::test]
async fn texts_of_files_are_added_to_a_database_that_has_files() {
    let (_directory, path, old) = with_drawer(14).await;
    let data =
        "INSERT INTO drawer_items (id, drawer_id, title, search_key, version, last_actor_type,
                                  last_actor_id, last_actor_label, created_at, updated_at)
            SELECT value, 'drawer', 'Ion', 'ion', 1, 'user', 'ana', 'Ana', 0, 0
            FROM json_each('[\"first\", \"second\"]');
        INSERT INTO drawer_files (id, item_id, name, size_bytes, created_at, stored_at)
            SELECT 'file of ' || id, id, 'Ion.pdf', 7, 0, 0 FROM drawer_items";
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    old.close().await;

    let new = db::open(&path).await.unwrap();
    let files = "SELECT group_concat(id || ' ' || name || ' ' || size_bytes, ', ' ORDER BY id)
        FROM drawer_files WHERE item_id IS NOT NULL";
    let kept = "file of first Ion.pdf 7, file of second Ion.pdf 7";
    assert_eq!(pragma(&new, files).await, kept);

    let run = async |sql: &'static str| sqlx::query(sql).execute(&new).await.unwrap();
    run("INSERT INTO drawer_file_texts
             (file_id, item_id, content_md, search_key, char_count, size_bytes, actor_type, actor_id,
              actor_label, updated_at)
         SELECT id, item_id, 'Text', 'text', 4, 4, 'mcp', 'ana', 'Assistant', 0 FROM drawer_files")
    .await;
    let left = "SELECT coalesce(group_concat(file_id), '') FROM drawer_file_texts";
    // The file of a deleted item stays until it is deleted from the bucket, but not its text.
    run("DELETE FROM drawer_items WHERE id = 'first'").await;
    assert_eq!(pragma(&new, left).await, "file of second");
    let count = "SELECT COUNT(*) || '' FROM drawer_files";
    assert_eq!(pragma(&new, count).await, "2");
    run("DELETE FROM drawer_files WHERE id = 'file of second'").await;
    assert_eq!(pragma(&new, left).await, "");
}

#[tokio::test]
async fn the_inbox_and_its_deliveries_survive_the_dates_of_drawers() {
    let (_directory, path, old) = with_drawer(15).await;
    let data = "INSERT INTO users (id, email, name, role, created_at)
            VALUES ('ion', 'ion@example.com', 'Ion', 'member', 0);
        INSERT INTO task_lists (id, owner_id, name, visibility, version, last_actor_type,
                                last_actor_id, last_actor_label, created_at, updated_at)
            VALUES ('list', 'ana', 'Shopping', 'shared', 1, 'user', 'ana', 'Ana', 0, 0);
        INSERT INTO tasks (id, list_id, title, due_on, version, last_actor_type, last_actor_id,
                           last_actor_label, created_at, updated_at)
            VALUES ('task', 'list', 'Milk', '2027-01-05', 1, 'user', 'ana', 'Ana', 0, 0);
        INSERT INTO drawer_items (id, drawer_id, title, due_on, search_key, version,
                                  last_actor_type, last_actor_id, last_actor_label, created_at,
                                  updated_at)
            VALUES ('item', 'drawer', 'Car', '2027-03-01', 'car', 1, 'user', 'ana', 'Ana', 0, 0);
        INSERT INTO inbox_items (id, user_id, kind, list_id, task_id, occurs_on, caused_by, cause,
                                 visible_at, created_at, acknowledged_at)
            VALUES ('shared', 'ion', 'list_shared', 'list', NULL, NULL, 'ana', 'a', 1, 2, 3),
                   ('assigned', 'ion', 'task_assigned', 'list', 'task', NULL, 'ana', 'b', 4, 5, NULL),
                   ('reminder', 'ion', 'reminder', 'list', 'task', '2027-01-05', NULL, 'c', 6, 7,
                    NULL);
        INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
            VALUES ('client', 'dcr', 'Assistant', '[]', 0);
        INSERT INTO oauth_grants (id, user_id, client_id, client_name, scopes, created_at)
            VALUES ('grant', 'ion', 'client', 'Assistant', 'tasks:read', 0);
        INSERT INTO event_subscriptions (id, user_id, grant_id, url, arguments, secret, verified_at,
                                         after_item, expires_at, created_at)
            VALUES ('subscription', 'ion', 'grant', 'https://example.com', '{}', 'secret', 0, '', 9,
                    0);
        INSERT INTO event_deliveries (subscription_id, item_id, attempts, next_attempt_at)
            VALUES ('subscription', 'shared', 1, NULL), ('subscription', 'reminder', 3, 8)";
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    let inbox = "SELECT group_concat(concat_ws('|', id, user_id, kind, list_id, task_id, occurs_on,
            caused_by, cause, visible_at, created_at, acknowledged_at), ' ' ORDER BY id)
        FROM inbox_items";
    let deliveries = "SELECT group_concat(concat_ws('|', subscription_id, item_id, attempts,
            coalesce(next_attempt_at, '-')), ' ' ORDER BY item_id) FROM event_deliveries";
    let before = (pragma(&old, inbox).await, pragma(&old, deliveries).await);
    assert_eq!(
        before.1,
        "subscription|reminder|3|8 subscription|shared|1|-"
    );
    old.close().await;

    let new = db::open(&path).await.unwrap();
    let after = (pragma(&new, inbox).await, pragma(&new, deliveries).await);
    assert_eq!(after, before);
    let broken = "SELECT COUNT(*) || '' FROM pragma_foreign_key_check";
    assert_eq!(pragma(&new, broken).await, "0");
    let indexes = "SELECT group_concat(name, ' ' ORDER BY name) FROM sqlite_schema
        WHERE type = 'index' AND tbl_name = 'inbox_items' AND sql IS NOT NULL";
    assert_eq!(
        pragma(&new, indexes).await,
        "inbox_items_age inbox_items_caused_by inbox_items_drawer inbox_items_drawer_item \
         inbox_items_list inbox_items_open inbox_items_task"
    );

    // Each kind has exactly what it is about.
    for (kind, list, task, drawer, item, day, valid) in [
        ("list_shared", 1, 0, 0, 0, 0, true),
        ("list_shared", 1, 1, 0, 0, 0, false),
        ("list_shared", 0, 0, 0, 0, 0, false),
        ("task_assigned", 1, 1, 0, 0, 0, true),
        ("task_assigned", 1, 0, 0, 0, 0, false),
        ("task_assigned", 1, 1, 0, 0, 1, false),
        ("reminder", 1, 1, 0, 0, 1, true),
        ("reminder", 1, 1, 0, 0, 0, false),
        ("reminder", 1, 1, 1, 0, 1, false),
        ("drawer_due", 0, 0, 1, 1, 1, true),
        ("drawer_due", 0, 0, 1, 1, 0, false),
        ("drawer_due", 0, 0, 1, 0, 1, false),
        ("drawer_due", 0, 0, 0, 1, 1, false),
        ("drawer_due", 1, 0, 1, 1, 1, false),
        ("drawer_due", 0, 1, 1, 1, 1, false),
        ("other", 1, 0, 0, 0, 0, false),
    ] {
        let insert = "INSERT INTO inbox_items (id, user_id, kind, list_id, task_id, drawer_id,
                drawer_item_id, occurs_on, cause, visible_at, created_at)
            VALUES (hex(randomblob(8)), 'ion', ?, iif(?, 'list', NULL), iif(?, 'task', NULL),
                iif(?, 'drawer', NULL), iif(?, 'item', NULL), iif(?, '2027-03-01', NULL),
                hex(randomblob(8)), 0, 0)";
        let mut query = sqlx::query(insert).bind(kind);
        for given in [list, task, drawer, item, day] {
            query = query.bind(given);
        }
        let about = (list, task, drawer, item, day);
        let inserted = query.execute(&new).await;
        assert_eq!(inserted.is_ok(), valid, "{kind} {about:?}");
    }

    let run = async |sql: &'static str| sqlx::query(sql).execute(&new).await;
    for refused in [
        "UPDATE drawer_items SET remind_days_before = 366, remind_since = 0",
        "UPDATE drawer_items SET remind_days_before = 30",
        "UPDATE drawer_items SET remind_days_before = 30, remind_since = 0, due_on = NULL",
    ] {
        assert!(run(refused).await.is_err(), "{refused}");
    }
    let reminder = "UPDATE drawer_items SET remind_days_before = 30, remind_since = 0";
    run(reminder).await.unwrap();
    // What was told goes with the item.
    run("DELETE FROM drawer_items").await.unwrap();
    let left = "SELECT COUNT(*) || '' FROM inbox_items WHERE kind = 'drawer_due'";
    assert_eq!(pragma(&new, left).await, "0");
}

#[tokio::test]
async fn the_items_of_drawers_survive_their_history() {
    let (_directory, path, old) = with_drawer(16).await;
    let data = r#"INSERT INTO drawers (id, owner_id, name, visibility, view_spec, version, last_actor_type,
                             last_actor_id, last_actor_label, created_at, updated_at)
            VALUES ('shared', 'ana', 'Books', 'shared', '{}', 1, 'mcp', 'ana', 'Assistant', 3, 4);
        INSERT INTO drawer_items (id, drawer_id, title, notes, fields, due_on, remind_days_before,
                                  remind_since, search_key, version, last_actor_type, last_actor_id,
                                  last_actor_label, created_at, updated_at)
            VALUES ('car', 'drawer', 'Car', 'Red', '{"km":"10"}', '2027-03-01', 30, 5, 'car red 10',
                    4, 'user', 'ana', 'Ana', 5, 6),
                   ('book', 'shared', 'Ion', '', '{}', NULL, NULL, NULL, 'ion', 1, 'user', 'ana',
                    'Ana', 7, 8)"#;
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    let drawers = "SELECT group_concat(concat_ws('|', id, owner_id, name, visibility, view_spec,
            version, last_actor_type, last_actor_label, created_at, updated_at), ' ' ORDER BY id)
        FROM drawers";
    let items = "SELECT group_concat(concat_ws('|', id, drawer_id, title, notes, fields, due_on,
            remind_days_before, remind_since, search_key, version, created_at, updated_at), ' '
            ORDER BY id)
        FROM drawer_items";
    let before = (pragma(&old, drawers).await, pragma(&old, items).await);
    old.close().await;

    let new = db::open(&path).await.unwrap();
    let after = (pragma(&new, drawers).await, pragma(&new, items).await);
    assert_eq!(after, before);
    let history_from = "SELECT group_concat(history_from, ' ') FROM drawers";
    assert_eq!(pragma(&new, history_from).await, "0 0");

    for (item, version, actor, valid) in [
        ("car", 1, "user", true),
        ("car", 2, "mcp", true),
        ("book", 1, "user", true),
        // Each version was replaced only once.
        ("car", 1, "user", false),
        ("car", 3, "system", false),
        ("missing", 1, "user", false),
    ] {
        let insert =
            "INSERT INTO drawer_item_revisions (id, item_id, version, title, notes, fields,
                actor_type, actor_id, actor_label, created_at)
            VALUES (hex(randomblob(8)), ?, ?, 'Old', '', '{}', ?, 'ana', 'Ana', 0)";
        let query = sqlx::query(insert).bind(item).bind(version).bind(actor);
        let inserted = query.execute(&new).await;
        assert_eq!(inserted.is_ok(), valid, "{item} {version} {actor}");
    }
    let delete = sqlx::query("DELETE FROM drawer_items WHERE id = 'car'");
    delete.execute(&new).await.unwrap();
    let left = "SELECT group_concat(item_id, ' ') FROM drawer_item_revisions";
    assert_eq!(pragma(&new, left).await, "book");
}

#[tokio::test]
async fn links_are_added_to_a_database_that_has_items() {
    let (_directory, path, old) = with_drawer(17).await;
    let data =
        "INSERT INTO drawer_items (id, drawer_id, title, search_key, version, last_actor_type,
                                  last_actor_id, last_actor_label, created_at, updated_at)
            SELECT value, 'drawer', 'Car', 'car', 1, 'user', 'ana', 'Ana', 0, 0
            FROM json_each('[\"a\", \"b\", \"c\"]')";
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    old.close().await;

    let new = db::open(&path).await.unwrap();
    let kept = "SELECT group_concat(id || title, ' ' ORDER BY id) FROM drawer_items";
    assert_eq!(pragma(&new, kept).await, "aCar bCar cCar");
    for (first, second, kind, valid) in [
        ("a", "b", "user", true),
        ("b", "c", "mcp", true),
        // Twice, in the wrong order, to itself, to nothing, by nobody known.
        ("a", "b", "user", false),
        ("b", "a", "user", false),
        ("a", "a", "user", false),
        ("a", "missing", "user", false),
        ("a", "c", "other", false),
    ] {
        let insert = "INSERT INTO drawer_item_links
                (item_a, item_b, actor_type, actor_id, actor_label, created_at)
            VALUES (?, ?, ?, 'ana', 'Ana', 0)";
        let query = sqlx::query(insert).bind(first).bind(second).bind(kind);
        let inserted = query.execute(&new).await;
        assert_eq!(inserted.is_ok(), valid, "{first} {second} {kind}");
    }

    // A link goes with either of its items.
    let left = "SELECT coalesce(group_concat(item_a || item_b, ' ' ORDER BY item_a), '')
        FROM drawer_item_links";
    assert_eq!(pragma(&new, left).await, "ab bc");
    for (delete, expected) in [
        ("DELETE FROM drawer_items WHERE id = 'a'", "bc"),
        ("DELETE FROM drawer_items WHERE id = 'c'", ""),
    ] {
        sqlx::query(delete).execute(&new).await.unwrap();
        assert_eq!(pragma(&new, left).await, expected);
    }
}

#[tokio::test]
async fn memories_from_before_versions_stay_as_they_were() {
    let (_directory, path, old) = with_drawer(18).await;
    let data = "INSERT INTO memories (id, owner_id, visibility, topic, text, search_key, version,
                              last_actor_type, last_actor_id, last_actor_label, created_at,
                              updated_at)
            VALUES ('bus', 'ana', 'private', 'Școală', 'Bea takes the BUS', 'școală bea takes the bus',
                    7, 'mcp', 'ion', 'Assistant', 5, 6),
                   ('nuts', 'ana', 'shared', '', 'No nuts', ' no nuts', 1, 'user', 'ana', 'Ana', 7, 7)";
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    let before =
        "SELECT group_concat(concat_ws('|', id, owner_id, visibility, topic, text, search_key,
            version, last_actor_type, last_actor_id, last_actor_label, created_at, updated_at), ' '
            ORDER BY id)
        FROM memories";
    let before = pragma(&old, before).await;
    old.close().await;

    let new = db::open(&path).await.unwrap();
    // One row for each memory: lost versions are not made up.
    let after =
        "SELECT group_concat(concat_ws('|', id, owner_id, visibility, topic, text, search_key,
            version, last_actor_type, last_actor_id, last_actor_label, created_at, updated_at), ' '
            ORDER BY id)
        FROM memories JOIN memory_versions ON memory_id = id";
    assert_eq!(pragma(&new, after).await, before);
    let broken = "SELECT COUNT(*) || '' FROM pragma_foreign_key_check";
    assert_eq!(pragma(&new, broken).await, "0");
    let indexes = "SELECT group_concat(name, ' ' ORDER BY name) FROM sqlite_schema
        WHERE type = 'index' AND tbl_name = 'memories' AND sql IS NOT NULL";
    assert_eq!(pragma(&new, indexes).await, "idx_memories_owner");

    for (memory, version, visibility, actor, valid) in [
        ("bus", 8, "private", "user", true),
        ("bus", 7, "private", "user", false),
        ("bus", 9, "public", "user", false),
        ("bus", 9, "private", "system", false),
        ("missing", 1, "private", "user", false),
    ] {
        let insert =
            "INSERT INTO memory_versions (memory_id, version, visibility, text, search_key,
                last_actor_type, last_actor_id, last_actor_label, updated_at)
            VALUES (?, ?, ?, 'Text', ' text', ?, 'ana', 'Ana', 0)";
        let query = sqlx::query(insert).bind(memory).bind(version);
        let inserted = query.bind(visibility).bind(actor).execute(&new).await;
        assert_eq!(
            inserted.is_ok(),
            valid,
            "{memory} {version} {visibility} {actor}"
        );
    }
    let delete = sqlx::query("DELETE FROM memories WHERE id = 'bus'");
    delete.execute(&new).await.unwrap();
    let left = "SELECT group_concat(memory_id, ' ') FROM memory_versions";
    assert_eq!(pragma(&new, left).await, "nuts");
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

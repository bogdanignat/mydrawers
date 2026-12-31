use mydrawers::{
    drawers::{
        Result,
        files::{
            self, NewFile,
            text::{self, TextChange, TextSize},
        },
        items,
        model::{Actor, ItemFilter, Visibility::Private},
        search::search,
        trash,
    },
    storage::Storage,
};
use serde_json::{Value, from_str, json};

use crate::{
    add,
    common::{drawers::share_with, family::Family, mcp::Client},
    drawer,
    files::Shelf,
    outcome, state, titled,
};

const READ: &str = "drawer_files_text_read";
const WRITE: &str = "drawer_files_text_write";
const COUNT: &str = "SELECT COUNT(*) FROM drawer_file_texts";

/// A shelf whose item has one stored file, and the id of the file.
async fn with_file() -> (Shelf, String) {
    let shelf = Shelf::new().await;
    let file = add_file(&shelf).await;
    (shelf, file)
}

/// Returns the id of the file.
async fn add_file(shelf: &Shelf) -> String {
    let file = NewFile::new("Ion.pdf", "content".into());
    assert_eq!(shelf.upload(&Storage::in_memory(), file).await, "ok");
    let (db, owner) = (shelf.family.db(), &shelf.family.owner);
    let files = files::list_for_item(db, owner, &shelf.item).await.unwrap();
    files.last().unwrap().id.clone()
}

/// Replaces the text of the file.
async fn write(shelf: &Shelf, actor: &Actor, file: &str, text: &str) -> Result<TextSize> {
    let (db, drawer, item) = (shelf.family.db(), &shelf.drawer, &shelf.item);
    let change = TextChange {
        text,
        append: false,
        expected_chars: None,
    };
    text::write(db, actor, drawer, item, file, change).await
}

async fn read(shelf: &Shelf, actor: &Actor, file: &str) -> Result<String> {
    let (db, drawer, item) = (shelf.family.db(), &shelf.drawer, &shelf.item);
    let part = text::read(db, actor, drawer, item, file, 0, 100).await?;
    Ok(part.text)
}

/// `base` with the keys of `more`.
fn with(base: &Value, more: Value) -> Value {
    let mut call = base.clone();
    let keys = more.as_object().unwrap().clone();
    call.as_object_mut().unwrap().extend(keys);
    call
}

/// The metadata and the text that the tool returns.
async fn read_part(client: &Client<'_>, arguments: Value) -> (Value, String) {
    let result = client.call(READ, arguments).await;
    assert_eq!(result["isError"], false, "{result}");
    assert!(result.get("structuredContent").is_none(), "{result}");
    let [about, text] = &result["content"].as_array().unwrap()[..] else {
        panic!("{result}");
    };
    let about = from_str(about["text"].as_str().unwrap()).unwrap();
    (about, text["text"].as_str().unwrap().to_owned())
}

#[tokio::test]
async fn a_text_is_written_and_read_in_parts_through_the_tools() {
    let (shelf, file) = with_file().await;
    let client = Client::new(&shelf.family.app, &shelf.family.member, "drawers:write").await;
    let item = json!({ "drawer_id": shelf.drawer, "item_id": shelf.item });
    let place = with(&item, json!({ "file_id": file }));

    let empty = json!({
        "file_id": file, "file_name": "Ion.pdf", "item_id": shelf.item, "drawer_id": shelf.drawer,
        "has_text": false, "total_chars": 0, "truncated": false,
    });
    let nothing = (empty.clone(), String::new());
    assert_eq!(read_part(&client, place.clone()).await, nothing);
    let known = client.ok("drawer_items_read", item.clone()).await["files"][0].clone();
    assert_eq!(known["has_text"], false);
    assert!(known.get("text_chars").is_none());

    // Characters, not bytes.
    let new = with(&place, json!({ "text": "# Țară" }));
    let written = client.ok(WRITE, new).await;
    let expected = json!({ "file_id": file, "has_text": true, "total_chars": 6, "size_bytes": 8 });
    assert_eq!(written, expected);
    let next = json!({ "text": "\nși mare", "append": true, "expected_chars": 6 });
    let next = with(&place, next);
    let written = client.ok(WRITE, next.clone()).await;
    assert_eq!(written["total_chars"], 14);
    // The same part again.
    let before = state(&shelf.family).await;
    let refused = client.refused(WRITE, next).await;
    assert!(
        refused.contains("has 14 characters now, not 6"),
        "{refused}"
    );
    for wrong in [
        json!({ "text": "x", "expected_chars": 13 }),
        json!({ "text": "", "append": true, "expected_chars": 14 }),
    ] {
        client.refused(WRITE, with(&place, wrong)).await;
    }
    let blind = with(&place, json!({ "text": "x", "append": true }));
    let refused = client.refused(WRITE, blind).await;
    assert!(
        refused.contains("Send expected_chars when appending"),
        "{refused}"
    );
    assert_eq!(state(&shelf.family).await, before);

    let mut parts = Vec::new();
    let mut offset = json!(0);
    while !offset.is_null() {
        let part = with(&place, json!({ "offset": offset, "limit": 6 }));
        let (about, text) = read_part(&client, part).await;
        assert_eq!(about["total_chars"], 14);
        assert_eq!(about["written_by"], "Assistant");
        assert!(about["updated_at"].is_string());
        assert_eq!(about["truncated"], about.get("next_offset").is_some());
        offset = about["next_offset"].clone();
        parts.push(text);
    }
    assert_eq!(parts, ["# Țară", "\nși ma", "re"]);
    // Exactly at the end, then after it.
    for (offset, expected) in [(8, "i mare"), (20, "")] {
        let part = with(&place, json!({ "offset": offset, "limit": 6 }));
        let (about, text) = read_part(&client, part).await;
        assert_eq!((&about["truncated"], &*text), (&json!(false), expected));
    }
    let read = client.ok("drawer_items_read", item).await;
    assert_eq!(read["files"][0]["has_text"], true);
    assert_eq!(read["files"][0]["text_chars"], 14);
    // A text is not a change of its item.
    assert_eq!(read["version"], 1);

    let new = with(&place, json!({ "text": "Other", "expected_chars": 14 }));
    client.ok(WRITE, new).await;
    assert_eq!(read_part(&client, place.clone()).await.1, "Other");
    let gone = client.ok(WRITE, with(&place, json!({ "text": "" }))).await;
    let expected = json!({ "file_id": file, "has_text": false, "total_chars": 0, "size_bytes": 0 });
    assert_eq!(gone, expected);
    assert_eq!(read_part(&client, place).await, nothing);
    assert_eq!(shelf.family.app.number(COUNT).await, 0);
}

#[tokio::test]
async fn a_token_that_only_reads_cannot_write_a_text() {
    let (shelf, file) = with_file().await;
    let place = json!({ "drawer_id": shelf.drawer, "item_id": shelf.item, "file_id": file });
    let client = Client::new(&shelf.family.app, &shelf.family.owner, "drawers:read").await;
    read_part(&client, place.clone()).await;
    let refused = client
        .refused(WRITE, with(&place, json!({ "text": "x" })))
        .await;
    assert!(refused.contains("can only read drawers"), "{refused}");
    assert_eq!(shelf.family.app.number(COUNT).await, 0);
}

#[tokio::test]
async fn texts_have_limits() {
    let (shelf, file) = with_file().await;
    let (db, app) = (shelf.family.db(), &shelf.family.app);
    let member = &shelf.family.member;
    let largest = "x".repeat(256 * 1024);
    let too_large = "ș".repeat(128 * 1024 + 1);
    let refused = write(&shelf, member, &file, &too_large).await;
    assert_eq!(outcome(refused), "invalid");
    assert_eq!(outcome(write(&shelf, member, &file, &largest).await), "ok");
    let more = TextChange {
        text: "x",
        append: true,
        expected_chars: Some(largest.len()),
    };
    let refused = text::write(db, member, &shelf.drawer, &shelf.item, &file, more).await;
    assert_eq!(outcome(refused), "invalid");

    // The texts count for the owner of the drawer, also those in the trash.
    let trashed = add(
        &shelf.family,
        &shelf.family.owner,
        &shelf.drawer,
        titled("Emma"),
    )
    .await;
    sqlx::query("UPDATE drawer_file_texts SET item_id = ?, size_bytes = 67108864 - 4")
        .bind(&trashed.id)
        .execute(db)
        .await
        .unwrap();
    app.execute("UPDATE drawer_items SET trashed_at = 1 WHERE title = 'Emma'")
        .await;
    let second = add_file(&shelf).await;
    let before = state(&shelf.family).await;
    let refused = write(&shelf, member, &second, "12345").await;
    assert_eq!(outcome(refused), "invalid");
    assert_eq!(state(&shelf.family).await, before);
    assert_eq!(outcome(write(&shelf, member, &second, "1234").await), "ok");
}

#[tokio::test]
async fn a_part_has_at_most_100_000_characters() {
    let (shelf, file) = with_file().await;
    let owner = &shelf.family.owner;
    let long: String = ('a'..='z').cycle().take(110_000).collect();
    write(&shelf, owner, &file, &long).await.unwrap();

    let client = Client::new(&shelf.family.app, owner, "drawers:read").await;
    let place = json!({ "drawer_id": shelf.drawer, "item_id": shelf.item, "file_id": file });
    let too_many = with(&place, json!({ "limit": 200_000 }));
    for (arguments, expected) in [(place, 50_000), (too_many, 100_000)] {
        let (about, text) = read_part(&client, arguments).await;
        assert_eq!(about["total_chars"], 110_000);
        assert_eq!(about["truncated"], true);
        assert_eq!(about["next_offset"], expected);
        assert!(text == long[..expected], "{expected}");
    }

    let (db, drawer, item) = (shelf.family.db(), &shelf.drawer, &shelf.item);
    let part = text::read(db, owner, drawer, item, &file, 0, 200_000).await;
    let part = part.unwrap();
    assert_eq!(part.next_offset, Some(100_000));
    assert!(part.text == long[..100_000]);
}

#[tokio::test]
async fn only_those_who_see_the_file_reach_its_text() {
    let (mut shelf, file) = with_file().await;
    let (member, admin) = (shelf.family.member.clone(), shelf.family.admin.clone());
    let owner = shelf.family.owner.clone();
    share_with(&shelf.family, &shelf.drawer, &[&member]).await;
    assert_eq!(outcome(write(&shelf, &member, &file, "Text").await), "ok");
    assert_eq!(read(&shelf, &owner, &file).await.unwrap(), "Text");

    let refused = async |shelf: &Shelf, actor: &Actor, file: &str| {
        let before = state(&shelf.family).await;
        assert_eq!(outcome(read(shelf, actor, file).await), "not found");
        assert_eq!(outcome(write(shelf, actor, file, "x").await), "not found");
        assert_eq!(state(&shelf.family).await, before);
    };
    refused(&shelf, &admin, &file).await;
    refused(&shelf, &owner, "missing").await;

    let waiting = "UPDATE drawer_files SET stored_at = NULL";
    shelf.family.app.execute(waiting).await;
    refused(&shelf, &owner, &file).await;
    let stored = "UPDATE drawer_files SET stored_at = 1";
    shelf.family.app.execute(stored).await;
    assert_eq!(read(&shelf, &owner, &file).await.unwrap(), "Text");

    for (trash, restore) in [
        (
            "UPDATE drawer_items SET trashed_at = 1",
            "UPDATE drawer_items SET trashed_at = NULL",
        ),
        (
            "UPDATE drawers SET trashed_at = 1",
            "UPDATE drawers SET trashed_at = NULL",
        ),
    ] {
        shelf.family.app.execute(trash).await;
        refused(&shelf, &owner, &file).await;
        shelf.family.app.execute(restore).await;
        assert_eq!(read(&shelf, &owner, &file).await.unwrap(), "Text");
    }

    // Disabled after the request was let in.
    let disable = "UPDATE users SET disabled_at = 1 WHERE name = 'Ion'";
    shelf.family.app.execute(disable).await;
    let before = state(&shelf.family).await;
    let disabled = write(&shelf, &member, &file, "x").await;
    assert_eq!(outcome(disabled), "forbidden");
    assert_eq!(state(&shelf.family).await, before);

    // Another item of the drawer, then the right item with another drawer.
    let other = add(&shelf.family, &owner, &shelf.drawer, titled("Emma")).await;
    let item = std::mem::replace(&mut shelf.item, other.id);
    refused(&shelf, &owner, &file).await;
    shelf.item = item;
    shelf.drawer = drawer(&shelf.family, &owner, Private).await.id;
    refused(&shelf, &owner, &file).await;
}

#[tokio::test]
async fn a_text_goes_with_its_file_its_item_and_its_drawer() {
    for deleted in ["file", "item", "drawer"] {
        let (shelf, file) = with_file().await;
        let (db, owner) = (shelf.family.db(), &shelf.family.owner);
        let (drawer, item) = (&shelf.drawer, &shelf.item);
        write(&shelf, owner, &file, "Text").await.unwrap();
        match deleted {
            "file" => files::delete(db, None, owner, drawer, item, &file).await,
            "item" => {
                let ids = std::slice::from_ref(item);
                trash::put_items(db, owner, drawer, ids).await.unwrap();
                trash::purge_item(db, owner, drawer, item).await
            }
            _ => {
                trash::put_drawer(db, owner, drawer).await.unwrap();
                trash::purge_drawer(db, owner, drawer).await
            }
        }
        .unwrap();
        assert_eq!(shelf.family.app.number(COUNT).await, 0, "{deleted}");
        // The file itself still waits for a storage.
        assert_eq!(shelf.known().await[0], 1, "{deleted}");
    }
}

/// How many items have the words, in all drawers and in this one.
async fn found(family: &Family, actor: &Actor, drawer: &str, query: &str) -> [usize; 2] {
    let everywhere = search(family.db(), actor, query, 100).await.unwrap();
    let filter = ItemFilter {
        query: query.to_owned(),
        ..ItemFilter::default()
    };
    let here = items::list(family.db(), actor, drawer, &filter).await;
    [everywhere.len(), here.unwrap().items.len()]
}

#[tokio::test]
async fn items_are_found_by_the_texts_of_their_files() {
    let (shelf, file) = with_file().await;
    let (family, drawer) = (&shelf.family, &shelf.drawer);
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    add(family, owner, drawer, titled("Emma")).await;
    let second = add_file(&shelf).await;
    write(&shelf, owner, &file, "Pădurea spânzuraților")
        .await
        .unwrap();
    write(&shelf, owner, &second, "Ediția lui ȘTEFAN")
        .await
        .unwrap();

    // The title of the item is Ion. The last ones have words from both files.
    for query in [
        "padurea",
        "SPÂNZURAȚILOR",
        "ion stefan",
        "stefan padurea ion",
    ] {
        assert_eq!(
            found(family, member, drawer, query).await,
            [1, 1],
            "{query}"
        );
    }
    for query in ["emma padurea", "padurea missing", "p%a"] {
        assert_eq!(
            found(family, member, drawer, query).await,
            [0, 0],
            "{query}"
        );
    }
    let client = Client::new(&family.app, member, "drawers:read").await;
    let query = json!({ "drawer_id": drawer, "query": "ion stefan" });
    let listed = client.ok("drawer_items_list", query).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);

    let deleted = files::delete(db, None, owner, drawer, &shelf.item, &second).await;
    deleted.unwrap();
    assert_eq!(found(family, member, drawer, "stefan").await, [0, 0]);
    assert_eq!(found(family, member, drawer, "padurea").await, [1, 1]);

    share_with(family, drawer, &[]).await;
    let hidden = search(db, member, "padurea", 100).await.unwrap();
    assert!(hidden.is_empty());
    let ids = std::slice::from_ref(&shelf.item);
    trash::put_items(db, owner, drawer, ids).await.unwrap();
    assert_eq!(found(family, owner, drawer, "padurea").await, [0, 0]);
    trash::restore_item(db, owner, drawer, &shelf.item)
        .await
        .unwrap();
    assert_eq!(found(family, owner, drawer, "padurea").await, [1, 1]);
    trash::put_drawer(db, owner, drawer).await.unwrap();
    let hidden = search(db, owner, "padurea", 100).await.unwrap();
    assert!(hidden.is_empty());
}

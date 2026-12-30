//! Files attached in a chat with ChatGPT, which gives only a link to them.

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use mydrawers::{
    drawers::model::Visibility::{Private, Shared},
    outbound::download::DownloadError,
    storage::Storage,
};
use serde_json::{Value, json};

use crate::{
    add,
    common::{
        drawers::{PNG, share_with, stored},
        log::Log,
        mcp::Client,
    },
    drawer,
    files::Shelf,
    titled,
    uploads::{Kind, connect, link, put, shelf_with},
};

const TOOL: &str = "drawer_files_add";
const LINK: &str = "https://files.oaiusercontent.com/file-abc?sig=signed";

/// The links that the server was asked to download.
type Asked = Arc<Mutex<Vec<String>>>;

/// Instead of the internet, answers with `answer` after it runs `sql`.
fn answer_with(
    shelf: &mut Shelf,
    sql: &'static str,
    answer: Result<&'static [u8], DownloadError>,
) -> Asked {
    let asked = Asked::default();
    let (db, seen) = (shelf.family.db().clone(), asked.clone());
    shelf.family.app.state.download_file = Arc::new(move |url| {
        seen.lock().unwrap().push(url.into());
        let db = db.clone();
        Box::pin(async move {
            sqlx::query(sql).execute(&db).await.unwrap();
            answer.map(Into::into)
        })
    });
    asked
}

fn arguments(shelf: &Shelf, link: &str) -> Value {
    json!({
        "drawer_id": shelf.drawer,
        "item_id": shelf.item,
        "file": { "download_url": link, "file_id": "file-secret" },
    })
}

#[tokio::test]
async fn chatgpt_finds_the_file_in_the_form_it_asks_for() {
    let shelf = Shelf::new().await;
    let access = connect(&shelf, Kind::Personal).await;
    let client = Client::with_token(&shelf.family.app, &access);
    let listed = client.request("tools/list", json!({})).await;
    let tools = listed["result"]["tools"].as_array().unwrap();
    let mut tool = tools
        .iter()
        .find(|tool| tool["name"] == TOOL)
        .unwrap()
        .clone();
    assert_eq!(tool["_meta"], json!({ "openai/fileParams": ["file"] }));
    assert_eq!(tool["annotations"]["openWorldHint"], true);

    let schema = &mut tool["inputSchema"];
    assert_eq!(schema["required"], json!(["drawer_id", "item_id", "file"]));
    let file = schema["properties"]["file"].as_object_mut().unwrap();
    assert!(file.remove("description").is_some());
    let expected = json!({
        "type": "object",
        "properties": {
            "download_url": { "type": "string" },
            "file_id": { "type": "string" },
            "mime_type": { "type": "string" },
            "file_name": { "type": "string" },
        },
        "required": ["download_url", "file_id"],
    });
    assert_eq!(json!(file), expected);
}

#[tokio::test]
async fn an_attached_file_is_added_from_each_kind_of_app() {
    for kind in [Kind::OAuth, Kind::Personal] {
        let log = Log::start();
        let storage = Storage::in_memory();
        let mut shelf = shelf_with(&storage).await;
        let asked = answer_with(&mut shelf, "SELECT 1", Ok(PNG));
        let access = connect(&shelf, kind).await;
        let client = Client::with_token(&shelf.family.app, &access);
        let mut call = arguments(&shelf, LINK);
        call["file"]["file_name"] = json!("Books/Ion.png");
        call["file"]["mime_type"] = json!("image/png");
        // ChatGPT may add others.
        call["file"]["size"] = json!(20);
        let added = client.ok(TOOL, call).await;
        assert_eq!(*asked.lock().unwrap(), [LINK]);

        let (drawer, item) = (&shelf.drawer, &shelf.item);
        let place = json!({ "drawer_id": drawer, "item_id": item });
        let read = client.ok("drawer_items_read", place).await;
        let [file] = &read["files"].as_array().unwrap()[..] else {
            panic!("{read}");
        };
        let expected = json!({
            "id": file["id"], "name": "Ion.png", "size_bytes": PNG.len(),
            "web_url": format!("http://localhost:8080/drawers/{drawer}/items/{item}"),
        });
        assert_eq!(added, expected, "{kind:?}");
        assert_eq!((shelf.known().await, stored(&storage)), ([1, 1, 1], 1));
        let log = log.text();
        for secret in ["signed", "file-abc", "file-secret", "and the rest"] {
            assert!(!log.contains(secret), "{log}");
        }
    }
}

#[tokio::test]
async fn a_file_without_a_name_gets_one_from_its_type() {
    let mut shelf = shelf_with(&Storage::in_memory()).await;
    answer_with(&mut shelf, "SELECT 1", Ok(b"book"));
    let access = connect(&shelf, Kind::Personal).await;
    let client = Client::with_token(&shelf.family.app, &access);
    for (name, mime_type, expected) in [
        (json!(null), json!("application/pdf"), "file.pdf"),
        (json!(" "), json!("image/jpeg"), "file.jpg"),
        (json!(null), json!("image/png"), "file.png"),
        (json!(null), json!("image/webp"), "file.webp"),
        (json!(null), json!("image/gif"), "file.gif"),
        (json!(null), json!("text/html"), "file"),
        (json!(null), json!(null), "file"),
        (json!("Ion.epub"), json!("image/png"), "Ion.epub"),
    ] {
        let mut call = arguments(&shelf, LINK);
        call["file"]["file_name"] = name;
        call["file"]["mime_type"] = mime_type;
        assert_eq!(client.ok(TOOL, call).await["name"], expected);
    }
}

#[tokio::test]
async fn nothing_is_downloaded_for_a_call_that_is_refused() {
    let mut shelf = shelf_with(&Storage::in_memory()).await;
    let asked = answer_with(&mut shelf, "SELECT 1", Ok(b"book"));
    let family = &shelf.family;
    let private = drawer(family, &family.owner, Private).await.id;
    let secret = add(family, &family.owner, &private, titled("Secret"))
        .await
        .id;
    let visible = drawer(family, &family.owner, Shared).await.id;
    let neighbour = add(family, &family.owner, &visible, titled("Emma")).await;
    let trashed = add(family, &family.owner, &shelf.drawer, titled("Old")).await;
    let trash = "UPDATE drawer_items SET trashed_at = 1 WHERE title = 'Old'";
    family.app.execute(trash).await;
    let access = connect(&shelf, Kind::Personal).await;
    let client = Client::with_token(&family.app, &access);

    let with = |field: &str, value: Value| {
        let mut call = arguments(&shelf, LINK);
        call[field] = value;
        call
    };
    let mut in_private = with("drawer_id", json!(private));
    in_private["item_id"] = json!(secret);
    let elsewhere = "https://files.example.com/file-abc?sig=signed";
    let log = Log::start();
    for (call, reason) in [
        (arguments(&shelf, elsewhere), "not a link to a file"),
        (arguments(&shelf, "file-abc signed"), "not a link to a file"),
        // The error must not repeat it.
        (with("file", json!(LINK)), "attached by the user"),
        (with("file", json!({ "file_id": "signed" })), "attached by"),
        (in_private, "This drawer does not exist"),
        (with("item_id", json!(secret)), "This item does not exist"),
        (with("drawer_id", json!(private)), "This drawer does not"),
        (with("item_id", json!(neighbour.id)), "This item does not"),
        (with("item_id", json!(trashed.id)), "This item does not"),
    ] {
        let refused = client.refused(TOOL, call).await;
        assert!(refused.contains(reason), "{reason}: {refused}");
        assert!(!refused.contains("signed"), "{refused}");
    }
    let log = log.text();
    assert!(log.contains("files.example.com"), "{log}");
    assert!(
        !log.contains("signed") && !log.contains("file-abc"),
        "{log}"
    );

    let mut without_storage = Shelf::new().await;
    let not_asked = answer_with(&mut without_storage, "SELECT 1", Ok(b"book"));
    let access = connect(&without_storage, Kind::Personal).await;
    let client = Client::with_token(&without_storage.family.app, &access);
    let call = arguments(&without_storage, LINK);
    let refused = client.refused(TOOL, call).await;
    assert!(refused.contains("no storage for files"), "{refused}");
    assert!(asked.lock().unwrap().is_empty());
    assert!(not_asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_download_that_fails_adds_nothing() {
    for (answer, reason) in [
        (Err(DownloadError::Unavailable), "could not be downloaded"),
        (Err(DownloadError::Refused), "attach the file again"),
        (Err(DownloadError::TooLarge), "at most 25 MB"),
        (Ok(&b""[..]), "is empty"),
    ] {
        let storage = Storage::in_memory();
        let mut shelf = shelf_with(&storage).await;
        answer_with(&mut shelf, "SELECT 1", answer);
        let access = connect(&shelf, Kind::Personal).await;
        let client = Client::with_token(&shelf.family.app, &access);
        let refused = client.refused(TOOL, arguments(&shelf, LINK)).await;
        assert!(refused.contains(reason), "{refused}");
        assert_eq!((shelf.known().await, stored(&storage)), ([0, 0, 1], 0));
    }
}

#[tokio::test]
async fn rights_lost_during_the_download_count() {
    let (oauth, personal) = (&[Kind::OAuth][..], &[Kind::Personal][..]);
    let both = &[Kind::OAuth, Kind::Personal][..];
    let (forbidden, missing) = ("may no longer add files", "does not exist");
    for (sql, kinds, reason) in [
        ("UPDATE oauth_grants SET revoked_at = 1", oauth, forbidden),
        (
            "UPDATE oauth_grants SET scopes = 'drawers:read'",
            oauth,
            forbidden,
        ),
        ("UPDATE mcp_tokens SET revoked_at = 1", personal, forbidden),
        (
            "UPDATE users SET disabled_at = 1 WHERE name = 'Ion'",
            both,
            forbidden,
        ),
        ("DELETE FROM drawer_members", both, missing),
        ("UPDATE drawer_items SET trashed_at = 1", both, missing),
    ] {
        for kind in kinds {
            let storage = Storage::in_memory();
            let mut shelf = shelf_with(&storage).await;
            share_with(&shelf.family, &shelf.drawer, &[&shelf.family.member]).await;
            let asked = answer_with(&mut shelf, sql, Ok(b"book"));
            let access = connect(&shelf, *kind).await;
            let client = Client::with_token(&shelf.family.app, &access);
            let refused = client.refused(TOOL, arguments(&shelf, LINK)).await;
            assert!(refused.contains(reason), "{sql}: {refused}");
            assert_eq!(asked.lock().unwrap().len(), 1, "{sql}");
            assert_eq!((shelf.known().await, stored(&storage)), ([0, 0, 1], 0));
        }
    }
}

#[tokio::test]
async fn downloads_and_uploads_share_the_same_4_places() {
    let mut shelf = shelf_with(&Storage::in_memory()).await;
    let slots = shelf.family.app.state.upload_slots.clone();
    let free = Arc::new(Mutex::new(Vec::new()));
    let (seen, during) = (free.clone(), slots.clone());
    shelf.family.app.state.download_file = Arc::new(move |_| {
        seen.lock().unwrap().push(during.available_permits());
        Box::pin(async { Ok("book".into()) })
    });
    let access = connect(&shelf, Kind::Personal).await;
    let client = Client::with_token(&shelf.family.app, &access);
    let upload = link(&shelf, &access, 4).await;

    let taken = slots.try_acquire_many(4).unwrap();
    let busy = client.refused(TOOL, arguments(&shelf, LINK)).await;
    assert!(busy.contains("too many files right now"), "{busy}");
    let refused = put(&shelf, &upload, b"book").await;
    assert_eq!(refused, StatusCode::SERVICE_UNAVAILABLE);
    assert!(free.lock().unwrap().is_empty());

    drop(taken);
    client.ok(TOOL, arguments(&shelf, LINK)).await;
    assert_eq!(*free.lock().unwrap(), [3]);
    assert_eq!(slots.available_permits(), 4);
}

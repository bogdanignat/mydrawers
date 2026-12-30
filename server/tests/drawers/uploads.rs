//! Files that an app adds with a link, without a browser.

use std::time::Duration;

use axum::{
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use mydrawers::{
    auth::session,
    db::begin_write,
    drawers::model::Visibility::Private,
    repo::{
        oauth_grants,
        oauth_tokens::{self, TokenKind},
    },
    secret::token_hash,
    storage::Storage,
};
use serde_json::{Value, json};
use tokio::{
    io::AsyncWriteExt,
    net::TcpStream,
    time::{Instant, pause, resume},
};

use crate::{
    add,
    common::{
        TestApp,
        drawers::{PNG, share_with, stored},
        log::Log,
        mcp::{Client, body, initialize, post, token},
        slow, text,
    },
    drawer,
    files::{Shelf, server},
    titled,
};

const TOOL: &str = "drawer_files_upload_link";
const LINKS: &str = "SELECT COUNT(*) FROM drawer_upload_links";

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    OAuth,
    Personal,
}

/// The token of an app that the member has connected.
pub async fn connect(shelf: &Shelf, kind: Kind) -> String {
    let (db, user_id, scopes) = (
        shelf.family.db(),
        &shelf.family.member.user.id,
        "drawers:write",
    );
    if let Kind::Personal = kind {
        return token(db, user_id, scopes).await;
    }
    let client = "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
        VALUES ('app', 'dcr', 'App', '[]', 0)";
    shelf.family.app.execute(client).await;
    let grant = oauth_grants::insert(db, user_id, "app", "App", scopes).await;
    let grant = grant.unwrap();
    for (kind, token) in [
        (TokenKind::Access, "mda_app"),
        (TokenKind::Refresh, "refresh"),
    ] {
        let added = oauth_tokens::insert(db, token_hash(token), &grant, kind, scopes, 3600).await;
        added.unwrap();
    }
    "mda_app".to_owned()
}

pub async fn shelf_with(storage: &Storage) -> Shelf {
    let mut shelf = Shelf::new().await;
    shelf.family.app.state.storage = Some(storage.clone());
    shelf
}

fn arguments(shelf: &Shelf, size: usize) -> Value {
    json!({
        "drawer_id": shelf.drawer, "item_id": shelf.item, "name": "Books/Ion.png",
        "size_bytes": size,
    })
}

/// The `Authorization` of a new link.
pub async fn link(shelf: &Shelf, token: &str, size: usize) -> String {
    let client = Client::with_token(&shelf.family.app, token);
    let link = client.ok(TOOL, arguments(shelf, size)).await;
    link["authorization"].as_str().unwrap().to_owned()
}

async fn send(app: &TestApp, headers: &[(&str, &str)], content: &[u8]) -> Response {
    let mut request = Request::put("/uploads");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    app.send(request.body(content.to_vec().into()).unwrap())
        .await
}

pub async fn put(shelf: &Shelf, authorization: &str, content: &[u8]) -> StatusCode {
    let headers = [("authorization", authorization)];
    send(&shelf.family.app, &headers, content).await.status()
}

fn start_of_request(authorization: &str) -> String {
    format!("PUT /uploads HTTP/1.1\r\nHost: localhost:8080\r\nAuthorization: {authorization}\r\n")
}

#[tokio::test]
async fn a_file_arrives_from_each_kind_of_app() {
    for kind in [Kind::OAuth, Kind::Personal] {
        let log = Log::start();
        let storage = Storage::in_memory();
        let shelf = shelf_with(&storage).await;
        let access = connect(&shelf, kind).await;
        let client = Client::with_token(&shelf.family.app, &access);
        let link = client.ok(TOOL, arguments(&shelf, PNG.len())).await;
        assert_eq!(link["url"], "http://localhost:8080/uploads");
        let authorization = link["authorization"].as_str().unwrap();
        let secret = authorization.strip_prefix("Bearer ").unwrap();
        assert!(secret.starts_with("mdu_"));
        let curl = link["curl"].as_str().unwrap();
        assert!(curl.contains("$UPLOAD_AUTHORIZATION") && !curl.contains("mdu_"));

        let row =
            "SELECT token_hash, concat_ws('|', item_id, user_id, grant_id, token_id, label, name)
            FROM drawer_upload_links";
        let row = sqlx::query_as::<_, (Vec<u8>, String)>(row);
        let (hash, others) = row.fetch_one(shelf.family.db()).await.unwrap();
        assert_eq!(hash, token_hash(secret));
        assert!(!others.contains("mdu_"), "{others}");

        let headers = [("authorization", authorization)];
        let added = send(&shelf.family.app, &headers, PNG).await;
        assert_eq!(added.status(), StatusCode::CREATED, "{kind:?}");
        assert_eq!(added.headers()[header::CACHE_CONTROL], "no-store");
        let item = json!({ "drawer_id": shelf.drawer, "item_id": shelf.item });
        let read = client.ok("drawer_items_read", item).await;
        let [file] = &read["files"].as_array().unwrap()[..] else {
            panic!("{read}");
        };
        assert_eq!(
            (&file["name"], &file["size_bytes"], &file["is_image"]),
            (&json!("Ion.png"), &json!(PNG.len()), &json!(true))
        );
        assert_eq!(stored(&storage), 1);
        assert!(!log.text().contains("mdu_"), "{}", log.text());
    }
}

#[tokio::test]
async fn of_two_requests_with_a_link_only_one_adds_the_file() {
    let storage = Storage::in_memory();
    let shelf = shelf_with(&storage).await;
    let access = connect(&shelf, Kind::Personal).await;
    let link = link(&shelf, &access, 4).await;
    let (first, second) = tokio::join!(put(&shelf, &link, b"book"), put(&shelf, &link, b"book"));
    let mut statuses = [first, second];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::CREATED, StatusCode::UNAUTHORIZED]);
    assert_eq!((shelf.known().await, stored(&storage)), ([1, 1, 1], 1));
}

#[tokio::test]
async fn only_the_token_of_a_link_is_accepted_and_only_there() {
    let shelf = shelf_with(&Storage::in_memory()).await;
    let app = &shelf.family.app;
    let access = connect(&shelf, Kind::Personal).await;
    let oauth = connect(&shelf, Kind::OAuth).await;
    let valid = link(&shelf, &access, 4).await;
    let used = link(&shelf, &access, 4).await;
    assert_eq!(put(&shelf, &used, b"book").await, StatusCode::CREATED);
    let expired = link(&shelf, &access, 4).await;
    let expire = "UPDATE drawer_upload_links SET expires_at = unixepoch()
        WHERE rowid = (SELECT MAX(rowid) FROM drawer_upload_links)";
    app.execute(expire).await;

    let session = session::create(shelf.family.db(), &shelf.family.member.user.id, None).await;
    let cookie = format!("mydrawers_session={}", session.unwrap().unwrap().expose());
    let unknown = format!("Bearer mdu_{}", "A".repeat(43));
    let (access, oauth) = (format!("Bearer {access}"), format!("Bearer {oauth}"));
    let basic = valid.replace("Bearer", "Basic");
    let name = "authorization";
    let mut answers = Vec::new();
    // None of them waits for the write lock, not even a token of the right form.
    let lock = begin_write(shelf.family.db()).await.unwrap();
    for headers in [
        &[][..],
        &[("cookie", &*cookie)],
        &[(name, "Bearer mdu_wrong")],
        &[(name, &unknown)],
        &[(name, &used)],
        &[(name, &expired)],
        &[(name, &access)],
        &[(name, &oauth)],
        &[(name, &basic)],
        &[(name, &valid), (name, &unknown)],
        &[(name, &unknown), (name, &valid)],
    ] {
        let refused = send(app, headers, b"book").await;
        assert_eq!(refused.status(), StatusCode::UNAUTHORIZED, "{headers:?}");
        assert_eq!(refused.headers()[header::CACHE_CONTROL], "no-store");
        answers.push(text(refused).await);
    }
    lock.rollback().await.unwrap();
    answers.dedup();
    assert_eq!(answers.len(), 1, "{answers:?}");

    let at_mcp = post()
        .header(header::HOST, "localhost:8080")
        .header(header::AUTHORIZATION, &valid);
    let refused = app.send(at_mcp.body(body(&initialize())).unwrap()).await;
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(shelf.known().await, [1, 1, 1]);
    // Nothing above has used it up.
    assert_eq!(put(&shelf, &valid, b"book").await, StatusCode::CREATED);
}

/// Sends the content in chunks, so without its length. Returns the whole answer.
async fn send_chunked(test: &TestApp, authorization: &str, chunks: &[&str]) -> String {
    let address = slow::serve(test).await;
    let mut request = start_of_request(authorization);
    request += "Connection: close\r\nTransfer-Encoding: chunked\r\n\r\n";
    for chunk in chunks {
        request += &format!("{:x}\r\n{chunk}\r\n", chunk.len());
    }
    request += "0\r\n\r\n";
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    slow::response(stream).await
}

#[tokio::test]
async fn the_file_must_have_the_declared_size() {
    let storage = Storage::in_memory();
    let shelf = shelf_with(&storage).await;
    let access = connect(&shelf, Kind::Personal).await;
    for (chunks, status) in [
        (&["bo", "oks"][..], "413"),
        (&["bo", "o"], "422"),
        (&[], "422"),
        (&["bo", "ok"], "201"),
    ] {
        let link = link(&shelf, &access, 4).await;
        let answer = send_chunked(&shelf.family.app, &link, chunks).await;
        let expected = format!("HTTP/1.1 {status} ");
        assert!(answer.starts_with(&expected), "{chunks:?}: {answer}");
        if status != "201" {
            assert!(answer.contains("exactly 4 bytes"), "{answer}");
        }
        let again = put(&shelf, &link, b"book").await;
        assert_eq!(again, StatusCode::UNAUTHORIZED, "{chunks:?}");
    }
    assert_eq!((shelf.known().await, stored(&storage)), ([1, 1, 1], 1));
}

#[tokio::test]
async fn a_file_that_does_not_arrive_is_given_up() {
    let storage = Storage::in_memory();
    let shelf = shelf_with(&storage).await;
    let access = connect(&shelf, Kind::Personal).await;
    let link = link(&shelf, &access, 4).await;
    let headers = start_of_request(&link);
    let mut stream = slow::send_headers(&shelf.family.app, &headers, 4).await;
    stream.write_all(b"bo").await.unwrap();

    // From now on the clock jumps to the next timer whenever there is nothing else to do.
    pause();
    let asked = Instant::now();
    let answer = slow::response(stream).await;
    let waited = asked.elapsed();
    // The database must not see the clock jump.
    resume();
    assert!(answer.starts_with("HTTP/1.1 408 "), "{answer}");
    assert!(answer.ends_with("\r\nThe file did not arrive in 2 minutes."));
    assert!(waited > Duration::from_secs(119), "{waited:?}");
    let again = put(&shelf, &link, b"book").await;
    assert_eq!(again, StatusCode::UNAUTHORIZED);
    assert_eq!((shelf.known().await, stored(&storage)), ([0, 0, 1], 0));
}

#[tokio::test]
async fn at_most_4_files_arrive_at_once() {
    let storage = Storage::in_memory();
    let shelf = shelf_with(&storage).await;
    let access = connect(&shelf, Kind::Personal).await;
    let server = slow::serve(&shelf.family.app).await;
    let mut uploads = Vec::new();
    for _ in 0..4 {
        let headers = start_of_request(&link(&shelf, &access, 4).await);
        uploads.push(slow::send_headers_to(server, &headers, 4).await);
    }
    let fifth = start_of_request(&link(&shelf, &access, 4).await);
    let busy = slow::response(slow::start_at(server, &fifth, 4).await).await;
    assert!(busy.starts_with("HTTP/1.1 503 "), "{busy}");
    assert!(busy.contains("\r\nretry-after: 10\r\n"), "{busy}");
    assert!(busy.contains("This upload link was not used"), "{busy}");
    // A stranger does not learn that the server is busy.
    let unknown = start_of_request(&format!("Bearer mdu_{}", "A".repeat(43)));
    let refused = slow::response(slow::start_at(server, &unknown, 4).await).await;
    assert!(refused.starts_with("HTTP/1.1 401 "), "{refused}");

    // Its slot is free when the first one has its answer, and the refused link takes it.
    let finish = async |mut upload: TcpStream| {
        upload.write_all(b"book").await.unwrap();
        let answer = slow::response(upload).await;
        assert!(answer.starts_with("HTTP/1.1 201 "), "{answer}");
    };
    finish(uploads.remove(0)).await;
    uploads.push(slow::send_headers_to(server, &fifth, 4).await);
    for upload in uploads {
        finish(upload).await;
    }
    assert_eq!((shelf.known().await, stored(&storage)), ([5, 5, 1], 5));
}

#[tokio::test]
async fn a_link_is_used_up_also_when_the_storage_is_gone() {
    let mut shelf = shelf_with(&Storage::in_memory()).await;
    let access = connect(&shelf, Kind::Personal).await;
    let link = link(&shelf, &access, 4).await;
    // `slow` starts the server again, now without a storage. `put` still uses the one from before.
    shelf.family.app.state.storage = None;
    let stream = slow::start(&shelf.family.app, &start_of_request(&link), 4).await;
    let answer = slow::response(stream).await;
    assert!(answer.starts_with("HTTP/1.1 503 "), "{answer}");
    let again = put(&shelf, &link, b"book").await;
    assert_eq!(again, StatusCode::UNAUTHORIZED);
    assert_eq!(shelf.known().await, [0, 0, 1]);
}

#[tokio::test]
async fn an_item_has_at_most_10_files_also_from_links() {
    let storage = Storage::in_memory();
    let shelf = shelf_with(&storage).await;
    let access = connect(&shelf, Kind::Personal).await;
    for _ in 0..10 {
        let link = link(&shelf, &access, 4).await;
        assert_eq!(put(&shelf, &link, b"book").await, StatusCode::CREATED);
    }
    let link = link(&shelf, &access, 4).await;
    let headers = [("authorization", &*link)];
    let refused = send(&shelf.family.app, &headers, b"book").await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(text(refused).await, "An item can have at most 10 files.");
    assert_eq!((shelf.known().await, stored(&storage)), ([10, 10, 1], 10));
}

#[tokio::test]
async fn a_request_is_refused_before_its_body_is_read() {
    let disable = "UPDATE users SET disabled_at = 1 WHERE name = 'Ion'";
    let of_owner = "UPDATE drawer_upload_links
        SET user_id = (SELECT id FROM users WHERE name = 'Ana')";
    let (oauth, personal) = (&[Kind::OAuth][..], &[Kind::Personal][..]);
    let both = &[Kind::OAuth, Kind::Personal][..];
    for (sql, kinds, status) in [
        ("UPDATE oauth_grants SET revoked_at = 1", oauth, "403"),
        (
            "UPDATE oauth_grants SET scopes = 'drawers:read'",
            oauth,
            "403",
        ),
        ("UPDATE mcp_tokens SET revoked_at = 1", personal, "403"),
        ("UPDATE mcp_tokens SET expires_at = 1", personal, "403"),
        (
            "UPDATE mcp_tokens SET scopes = 'drawers:read'",
            personal,
            "403",
        ),
        (disable, both, "403"),
        // Its owner may add files there, but the credential is not his.
        (of_owner, both, "403"),
        ("DELETE FROM drawer_members", both, "404"),
        ("UPDATE drawer_items SET trashed_at = 1", both, "404"),
        ("UPDATE drawers SET trashed_at = 1", both, "404"),
        ("DELETE FROM drawer_upload_links", both, "401"),
    ] {
        for kind in kinds {
            let storage = Storage::in_memory();
            let shelf = shelf_with(&storage).await;
            share_with(&shelf.family, &shelf.drawer, &[&shelf.family.member]).await;
            let access = connect(&shelf, *kind).await;
            let link = link(&shelf, &access, 4).await;
            shelf.family.app.execute(sql).await;
            // The body never comes, and the server does not ask for it with a 100.
            let headers = start_of_request(&link);
            let stream = slow::start(&shelf.family.app, &headers, 4).await;
            let answer = slow::response(stream).await;
            let expected = format!("HTTP/1.1 {status} ");
            assert!(answer.starts_with(&expected), "{sql}: {answer}");
            assert_eq!((shelf.known().await, stored(&storage)), ([0, 0, 1], 0));
            assert_eq!(shelf.family.app.number(LINKS).await, 0, "{sql}");
        }
    }
}

#[tokio::test]
async fn an_app_disconnected_during_the_upload_adds_nothing() {
    for (sql, kind) in [
        ("UPDATE oauth_grants SET revoked_at = 1", Kind::OAuth),
        ("UPDATE mcp_tokens SET revoked_at = 1", Kind::Personal),
    ] {
        // While the file is on its way to the server.
        let storage = Storage::in_memory();
        let shelf = shelf_with(&storage).await;
        let access = connect(&shelf, kind).await;
        let app = &shelf.family.app;
        let headers = start_of_request(&link(&shelf, &access, 4).await);
        let mut stream = slow::send_headers(app, &headers, 4).await;
        app.execute(sql).await;
        stream.write_all(b"book").await.unwrap();
        let answer = slow::response(stream).await;
        assert!(answer.starts_with("HTTP/1.1 403 "), "{sql}: {answer}");
        assert_eq!((shelf.known().await, stored(&storage)), ([0, 0, 1], 0));

        // While it is on its way to the storage.
        let mut shelf = Shelf::new().await;
        let (storage, requests) = server(&shelf.family, sql, StatusCode::OK).await;
        shelf.family.app.state.storage = Some(storage);
        let access = connect(&shelf, kind).await;
        let link = link(&shelf, &access, 4).await;
        let refused = put(&shelf, &link, b"book").await;
        assert_eq!(refused, StatusCode::FORBIDDEN, "{sql}");
        assert_eq!(shelf.known().await, [1, 0, 1], "{sql}");
        let requests = requests.lock().unwrap();
        let [(Method::PUT, added), (Method::DELETE, deleted)] = &requests[..] else {
            panic!("{sql}: {requests:?}");
        };
        assert_eq!(added, deleted, "{sql}");
    }
}

#[tokio::test]
async fn links_are_only_for_files_that_could_be_added() {
    let shelf = shelf_with(&Storage::in_memory()).await;
    let (family, access) = (&shelf.family, connect(&shelf, Kind::Personal).await);
    let private = drawer(family, &family.owner, Private).await.id;
    let secret = add(family, &family.owner, &private, titled("Secret")).await;
    let with = |drawer_id: &str, item_id: &str| {
        let mut call = arguments(&shelf, 4);
        call["drawer_id"] = json!(drawer_id);
        call["item_id"] = json!(item_id);
        call
    };
    let client = Client::with_token(&family.app, &access);
    let (size, missing) = ("between 1 byte and 25 MB", "This item does not exist");
    for (call, reason) in [
        (arguments(&shelf, 0), size),
        (arguments(&shelf, 25 * 1024 * 1024 + 1), size),
        (with(&private, &secret.id), missing),
        (with(&shelf.drawer, &secret.id), missing),
        (with(&private, &shelf.item), missing),
    ] {
        let refused = client.refused(TOOL, call).await;
        assert!(refused.contains(reason), "{refused}");
    }
    assert_eq!(family.app.number(LINKS).await, 0);

    let without_storage = Shelf::new().await;
    let access = connect(&without_storage, Kind::Personal).await;
    let client = Client::with_token(&without_storage.family.app, &access);
    let refused = client.refused(TOOL, arguments(&without_storage, 4)).await;
    assert!(refused.contains("no storage for files"), "{refused}");
}

#[tokio::test]
async fn a_user_has_at_most_20_unused_links() {
    let shelf = shelf_with(&Storage::in_memory()).await;
    let app = &shelf.family.app;
    let access = connect(&shelf, Kind::Personal).await;
    for _ in 0..20 {
        link(&shelf, &access, 4).await;
    }
    let client = Client::with_token(app, &access);
    let refused = client.refused(TOOL, arguments(&shelf, 4)).await;
    assert!(refused.contains("already 20 upload links"), "{refused}");
    app.execute("UPDATE drawer_upload_links SET expires_at = unixepoch() WHERE rowid <= 2")
        .await;
    link(&shelf, &access, 4).await;
    // The expired ones are gone.
    assert_eq!(app.number(LINKS).await, 19);
}

#[tokio::test]
async fn without_the_module_there_is_nowhere_to_send_a_file() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "notes,tasks")]).await;
    let missing = send(&app, &[("authorization", "Bearer mdu_x")], b"book").await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

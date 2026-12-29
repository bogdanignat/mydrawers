use std::sync::{Arc, Mutex};

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use mydrawers::{
    auth::session,
    config::S3Config,
    drawers::{
        files,
        model::{
            Drawer, DrawerFile, Item,
            Visibility::{self, Private, Shared},
        },
    },
    secret::Secret,
    storage::Storage,
};
use tokio::{io::AsyncWriteExt, net::TcpListener};

use crate::{
    common::{
        location,
        slow::{self, response, send_headers},
    },
    drawers::{add, new_drawer, spec, titled},
    markup::{HOSTILE, assert_clean},
    site::Site,
};

const PNG: &[u8] = b"\x89PNG\r\n\x1A\n and the rest";
const SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
const MULTIPART: &str = "multipart/form-data; boundary=limit";
const UNKNOWN: &str = "0193f5a0-7c1e-7b52-8a4e-3f2d1c0b9a87";

async fn site() -> Site {
    let mut site = Site::new().await;
    site.family.app.state.storage = Some(Storage::in_memory());
    site
}

fn stored(site: &Site) -> usize {
    let Some(Storage::Memory(files)) = &site.family.app.state.storage else {
        panic!("not in memory");
    };
    files.lock().unwrap().len()
}

fn form(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, content) in files {
        let start = format!(
            "--limit\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
             Content-Type: image/png\r\n\r\n"
        );
        body.extend([start.as_bytes(), content, b"\r\n"].concat());
    }
    body.extend(b"--limit--\r\n");
    body
}

async fn send(site: &Site, path: &str, cookie: &str, files: &[(&str, &[u8])]) -> Response {
    let request = Request::post(path)
        .header("sec-fetch-site", "same-origin")
        .header(header::COOKIE, cookie)
        .header(header::CONTENT_TYPE, MULTIPART);
    let request = request.body(Body::from(form(files))).unwrap();
    site.family.app.send(request).await
}

/// A drawer of the owner with one item.
async fn books(site: &Site, visibility: Visibility, layout: &str) -> (Drawer, Item) {
    let (db, owner) = (site.family.db(), &site.family.owner);
    let drawer = new_drawer(db, owner, visibility, spec(layout, "violet")).await;
    let item = add(db, owner, &drawer.id, titled("Ion")).await;
    (drawer, item)
}

fn page(item: &Item) -> String {
    format!("/drawers/{}/items/{}", item.drawer_id, item.id)
}

/// Adds a file as the owner.
async fn upload(site: &Site, item: &Item, name: &str, content: &[u8]) -> DrawerFile {
    let path = format!("{}/files", page(item));
    let sent = send(site, &path, &site.owner, &[(name, content)]).await;
    assert_eq!(sent.status(), StatusCode::SEE_OTHER, "{name}");
    assert_eq!(location(&sent), page(item));
    let files = files::list_for_item(site.family.db(), &site.family.owner, &item.id).await;
    files.unwrap().pop().unwrap()
}

#[tokio::test]
async fn nothing_is_uploaded_without_a_storage() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Private, "shelf").await;
    for path in [format!("/drawers/{}", drawer.id), page(&item)] {
        let shown = site.page(&path, &site.owner).await;
        assert!(!shown.contains("type=\"file\""), "{path}");
        let path = format!("{path}/files");
        let refused = send(&site, &path, &site.owner, &[("x", b"x")]).await;
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
        let refused = site.post(&path, &site.owner, &[]).await;
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
    let missing = site.get(&format!("/files/{UNKNOWN}"), &site.owner).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_real_images_are_shown_and_everything_is_downloaded() {
    let site = site().await;
    let (_, item) = books(&site, Shared, "shelf").await;
    for (name, content, image_type) in [
        ("Cină.png", PNG, Some("image/png")),
        ("a.txt", b"\xFF\xD8\xFF\xE0", Some("image/jpeg")),
        ("svg.png", SVG, None),
        (
            "html.png",
            b"<!doctype html><script>alert(1)</script>",
            None,
        ),
        ("Ion.epub", b"PK\x03\x04", None),
    ] {
        let file = upload(&site, &item, name, content).await;
        let path = format!("/files/{}", file.id);
        let download = site.get(&path, &site.member).await;
        let image = site.get(&format!("{path}/image"), &site.member).await;
        for response in [&download, &image] {
            let headers = response.headers();
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            assert_eq!(headers[header::CACHE_CONTROL], "no-store");
            assert!(headers.contains_key(header::CONTENT_SECURITY_POLICY));
        }
        assert_eq!(download.status(), StatusCode::OK, "{name}");
        let headers = download.headers();
        assert_eq!(headers[header::CONTENT_TYPE], "application/octet-stream");
        let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
        assert!(disposition.starts_with("attachment; "), "{disposition}");
        let body = axum::body::to_bytes(download.into_body(), 1000).await;
        assert_eq!(body.unwrap(), content, "{name}");

        let shown = site.page(&page(&item), &site.member).await;
        let picture = format!("src=\"{path}/image\"");
        assert_eq!(shown.contains(&picture), image_type.is_some(), "{name}");
        assert!(shown.contains(&format!("href=\"{path}\"")), "{name}");
        assert_clean(name, &shown);
        match image_type {
            Some(image_type) => {
                assert_eq!(image.status(), StatusCode::OK, "{name}");
                assert_eq!(image.headers()[header::CONTENT_TYPE], image_type);
                assert_eq!(image.headers()[header::CONTENT_DISPOSITION], "inline");
            }
            None => assert_eq!(image.status(), StatusCode::NOT_FOUND, "{name}"),
        }
    }
    let shown = site.page(&page(&item), &site.member).await;
    assert!(shown.contains("Cină.png") && shown.contains("4 B"));
}

#[tokio::test]
async fn each_file_added_to_a_drawer_becomes_an_item() {
    let site = site().await;
    for layout in ["shelf", "table", "list", "gallery"] {
        let (drawer, item) = books(&site, Shared, layout).await;
        let path = format!("/drawers/{}", drawer.id);
        let shown = site.page(&path, &site.member).await;
        assert!(shown.contains(&format!("action=\"{path}/files\"")));
        let books: [(&str, &[u8]); 2] = [("Dune - Frank Herbert.epub", b"book"), ("Emma.png", PNG)];
        let sent = send(&site, &format!("{path}/files"), &site.member, &books).await;
        assert_eq!(sent.status(), StatusCode::SEE_OTHER);
        assert_eq!(location(&sent), path);
        let cover = upload(&site, &item, "cover", PNG).await;

        let shown = site.page(&path, &site.owner).await;
        for title in [">Dune - Frank Herbert</a>", "Emma</a>"] {
            assert!(shown.contains(title), "{layout}: {title}");
        }
        assert_eq!(shown.matches("loading=\"lazy\"").count(), 2, "{layout}");
        assert!(shown.contains(&format!("src=\"/files/{}/image\"", cover.id)));
        let label = "aria-label=\"Download ";
        assert_eq!(shown.matches(label).count(), 1, "{layout}");
        assert!(shown.contains("Download Dune - Frank Herbert.epub"));
        assert_clean(layout, &shown);
        assert!(!shown.contains("style="), "{layout}");
    }
}

#[tokio::test]
async fn bad_uploads_leave_nothing() {
    let site = site().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let one = format!("{}/files", page(&item));
    let more = format!("/drawers/{}/files", drawer.id);
    let large = vec![0; 25 * 1024 * 1024 + 1];
    let huge = vec![0; 55 * 1024 * 1024];
    let no_file: [(&str, &[u8]); 1] = [("", b"")];
    let small: (&str, &[u8]) = ("x", b"x");
    let too_large = StatusCode::PAYLOAD_TOO_LARGE;
    let invalid = StatusCode::UNPROCESSABLE_ENTITY;
    for (path, files, status) in [
        (&one, &[("x", &large[..])][..], too_large),
        (&one, &[("x", &huge)], too_large),
        (&one, &no_file, invalid),
        (&one, &[small, small], invalid),
        (&more, &[small, ("y", &large)], too_large),
        (&more, &[("x", &huge)], too_large),
        (&more, &no_file, invalid),
        (&more, &[small; 21], invalid),
    ] {
        let refused = send(&site, path, &site.owner, files).await;
        assert_eq!(refused.status(), status, "{path}");
        let refused = send(&site, path, "", files).await;
        assert_eq!(location(&refused), "/login", "{path}");
    }
    let not_multipart = site.post(&one, &site.owner, &[]).await;
    assert_eq!(not_multipart.status(), StatusCode::BAD_REQUEST);
    let foreign = Request::post(&one)
        .header("sec-fetch-site", "cross-site")
        .header(header::COOKIE, &site.owner)
        .header(header::CONTENT_TYPE, MULTIPART);
    let foreign = foreign.body(form(&[small]).into()).unwrap();
    let refused = site.family.app.send(foreign).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);

    let app = &site.family.app;
    let files = app.number("SELECT COUNT(*) FROM drawer_files").await;
    let items = app.number("SELECT COUNT(*) FROM drawer_items").await;
    assert_eq!((files, items, stored(&site)), (0, 1, 0));
}

#[tokio::test]
async fn files_in_private_drawers_of_others_do_not_exist() {
    let site = site().await;
    let (drawer, item) = books(&site, Private, "shelf").await;
    let (_, other) = books(&site, Shared, "shelf").await;
    let file = upload(&site, &item, "Ion.png", PNG).await;
    let path = format!("/files/{}", file.id);
    let delete = |item: &Item| format!("{}{path}/delete", page(item));
    for cookie in [&site.member, &site.admin] {
        for path in [path.clone(), format!("{path}/image")] {
            let refused = site.get(&path, cookie).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        }
        for path in [delete(&item), delete(&other)] {
            let refused = site.post(&path, cookie, &[]).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        }
        let drawer = format!("/drawers/{}/files", drawer.id);
        for path in [drawer, format!("{}/files", page(&item))] {
            let refused = send(&site, &path, cookie, &[("x", b"x")]).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
    // Its owner has it only at its own item.
    let refused = site.post(&delete(&other), &site.owner, &[]).await;
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    let stranger = site.get(&path, "").await;
    assert!(location(&stranger).starts_with("/login"));
    assert_eq!(stored(&site), 1);
    let kept = site.get(&path, &site.owner).await;
    assert_eq!(kept.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_file_without_its_content_does_not_exist() {
    let site = site().await;
    let (_, item) = books(&site, Shared, "shelf").await;
    let id = upload(&site, &item, "Ion.png", PNG).await.id;
    let storage = site.family.app.state.storage.as_ref().unwrap();
    storage.delete(&format!("files/{id}")).await.unwrap();
    let paths = [format!("/files/{id}"), format!("/files/{id}/image")];
    for path in &paths {
        let missing = site.get(path, &site.owner).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let waiting = "UPDATE drawer_files SET stored_at = NULL";
    site.family.app.execute(waiting).await;
    for path in &paths {
        let missing = site.get(path, &site.owner).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let shown = site.page(&page(&item), &site.owner).await;
    assert!(shown.contains("There are no files."));
}

#[tokio::test]
async fn deleting_also_empties_the_storage() {
    let site = site().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let file = upload(&site, &item, "Ion.epub", b"book").await;
    upload(&site, &item, "Ion.png", PNG).await;
    let form = format!("{}/files/{}/delete", page(&item), file.id);
    let shown = site.page(&page(&item), &site.member).await;
    assert!(shown.contains(&format!("action=\"{form}\"")));
    assert_eq!(site.submit(&form, &site.member, &[]).await, page(&item));
    assert_eq!(stored(&site), 1);

    let form = format!("{}/delete", page(&item));
    site.submit(&form, &site.member, &[]).await;
    assert_eq!(stored(&site), 0);

    let item = add(
        site.family.db(),
        &site.family.owner,
        &drawer.id,
        titled("Ion"),
    );
    upload(&site, &item.await, "Ion.epub", b"book").await;
    assert_eq!(stored(&site), 1);
    let form = format!("/drawers/{}/delete", drawer.id);
    site.submit(&form, &site.owner, &[]).await;
    assert_eq!(stored(&site), 0);
    let known = site.family.app.number("SELECT COUNT(*) FROM drawer_files");
    assert_eq!(known.await, 0);
}

#[tokio::test]
async fn deleting_a_drawer_deletes_all_its_files() {
    let site = site().await;
    let (drawer, _) = books(&site, Private, "shelf").await;
    let path = format!("/drawers/{}", drawer.id);
    let file: (&str, &[u8]) = ("Ion.epub", b"book");
    for files in [&[file; 20][..], &[file; 5]] {
        let sent = send(&site, &format!("{path}/files"), &site.owner, files).await;
        assert_eq!(sent.status(), StatusCode::SEE_OTHER);
    }
    assert_eq!(stored(&site), 25);
    let form = format!("{path}/delete");
    site.submit(&form, &site.owner, &[]).await;
    assert_eq!(stored(&site), 0);
    let known = site.family.app.number("SELECT COUNT(*) FROM drawer_files");
    assert_eq!(known.await, 0);
}

#[tokio::test]
async fn hostile_names_are_shown_as_text() {
    let site = site().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    // As browsers send quotes.
    let name = HOSTILE.replace('"', "%22").replace('/', "");
    for (name, content) in [(&*name, &b"x"[..]), (&*format!("{name}.png"), PNG)] {
        upload(&site, &item, name, content).await;
    }
    for path in [format!("/drawers/{}", drawer.id), page(&item)] {
        let shown = site.page(&path, &site.owner).await;
        assert!(shown.contains("&#60;script&#62;"), "{path}");
        assert_clean(&path, &shown);
    }
}

fn headers(path: &str, cookie: &str) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:8080\r\nCookie: {cookie}\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Type: {MULTIPART}\r\n"
    )
}

#[tokio::test]
async fn signing_out_before_the_file_arrives_stores_nothing() {
    let site = site().await;
    let app = &site.family.app;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let drawer = format!("/drawers/{}", drawer.id);
    let paths = [&drawer, &page(&item)].map(|page| format!("{page}/files"));
    let body = form(&[("Emma.epub", b"book")]);
    let mut waiting = Vec::new();
    for path in &paths {
        // The body never comes: waiting for it would end in a 408.
        let stream = slow::start(app, &headers(path, ""), 100).await;
        let refused = response(stream).await;
        assert!(refused.contains("location: /login\r\n"), "{refused}");
        waiting.push(send_headers(app, &headers(path, &site.owner), body.len()).await);
    }
    let (_, token) = site.owner.split_once('=').unwrap();
    session::delete(site.family.db(), token).await.unwrap();
    for mut stream in waiting {
        stream.write_all(&body).await.unwrap();
        let refused = response(stream).await;
        assert!(refused.contains("location: /login"), "{refused}");
    }
    let files = app.number("SELECT COUNT(*) FROM drawer_files").await;
    let items = app.number("SELECT COUNT(*) FROM drawer_items").await;
    assert_eq!((files, items, stored(&site)), (0, 1, 0));
}

type Requests = Arc<Mutex<Vec<(Method, String)>>>;

/// An S3 server that ends all sessions while it receives a file. Also returns what it was asked.
async fn signing_out(site: &Site) -> (Storage, Requests) {
    let requests = Requests::default();
    let (db, seen) = (site.family.db().clone(), requests.clone());
    let answer = async move |request: Request<Body>| {
        let (method, path) = (request.method().clone(), request.uri().path().to_owned());
        if method == Method::PUT {
            let ended = sqlx::query("DELETE FROM sessions").execute(&db).await;
            ended.unwrap();
        }
        seen.lock().unwrap().push((method, path));
        StatusCode::OK
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = Router::new().fallback(answer);
    tokio::spawn(async { axum::serve(listener, server).await });
    let config = S3Config {
        endpoint: endpoint.parse().unwrap(),
        bucket: "bucket".to_owned(),
        region: "us-east-1".to_owned(),
        access_key_id: "id".to_owned(),
        secret_access_key: Secret::new("secret".to_owned()),
    };
    (Storage::s3(config).unwrap(), requests)
}

#[tokio::test]
async fn signing_out_while_the_file_is_stored_deletes_it() {
    for to_new_item in [false, true] {
        let mut site = Site::new().await;
        let (storage, requests) = signing_out(&site).await;
        site.family.app.state.storage = Some(storage);
        let (drawer, item) = books(&site, Shared, "shelf").await;
        let path = match to_new_item {
            true => format!("/drawers/{}/files", drawer.id),
            false => format!("{}/files", page(&item)),
        };
        let refused = send(&site, &path, &site.owner, &[("Emma.epub", b"book")]).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{path}");

        let app = &site.family.app;
        let ready = app.number("SELECT COUNT(stored_at) FROM drawer_files");
        let items = app.number("SELECT COUNT(*) FROM drawer_items");
        assert_eq!((ready.await, items.await), (0, 1), "{path}");
        let requests = requests.lock().unwrap();
        let [(Method::PUT, added), (Method::DELETE, deleted)] = &requests[..] else {
            panic!("{requests:?}");
        };
        assert_eq!(added, deleted);
    }
}

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use mydrawers::{
    auth::session,
    drawers::{
        files,
        model::{
            DrawerFile, Item,
            Visibility::{Private, Shared},
        },
    },
    storage::Storage,
};
use tokio::{io::AsyncWriteExt, net::TcpListener};

use crate::{
    common::{
        config,
        drawers::{self, PNG, share_with},
        location,
        slow::{self, response, send_headers},
    },
    drawers::{UNKNOWN, books},
    markup::{HOSTILE, assert_clean},
    site::Site,
};

const PDF: &[u8] = b"%PDF-1.7 and the rest";
const SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
const MULTIPART: &str = "multipart/form-data; boundary=limit";

async fn site() -> Site {
    let mut site = Site::new().await;
    site.family.app.state.storage = Some(Storage::in_memory());
    site
}

fn stored(site: &Site) -> usize {
    drawers::stored(site.family.app.state.storage.as_ref().unwrap())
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
async fn only_real_pdfs_are_opened_in_the_browser() {
    let site = site().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    for (name, content, is_linked, is_pdf) in [
        ("Warranty.PDF", PDF, true, true),
        ("warranty", PDF, false, true),
        (
            "html.pdf",
            b"<!doctype html><script>alert(1)</script>",
            true,
            false,
        ),
        ("svg.pdf", SVG, true, false),
        ("late.pdf", b"<script>%PDF-1.7", true, false),
        ("Ion.png", PNG, false, false),
    ] {
        let file = upload(&site, &item, name, content).await;
        let path = format!("/files/{}", file.id);
        let link = format!("href=\"{path}/pdf\" target=\"_blank\" rel=\"noopener\"");
        let shown = site.page(&page(&item), &site.member).await;
        assert_eq!(shown.contains(&link), is_linked, "{name}");
        assert!(shown.contains(&format!("href=\"{path}\"")), "{name}");
        assert_clean(name, &shown);

        let pdf = site.get(&format!("{path}/pdf"), &site.member).await;
        let headers = pdf.headers();
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert!(headers.contains_key(header::CONTENT_SECURITY_POLICY));
        if is_pdf {
            assert_eq!(pdf.status(), StatusCode::OK, "{name}");
            assert_eq!(headers[header::CONTENT_TYPE], "application/pdf");
            assert_eq!(headers[header::CONTENT_DISPOSITION], "inline");
            let body = axum::body::to_bytes(pdf.into_body(), 1000).await;
            assert_eq!(body.unwrap(), content, "{name}");
        } else {
            assert_eq!(pdf.status(), StatusCode::NOT_FOUND, "{name}");
        }

        let download = site.get(&path, &site.member).await;
        assert_eq!(download.status(), StatusCode::OK, "{name}");
        let headers = download.headers();
        assert_eq!(headers[header::CONTENT_TYPE], "application/octet-stream");
        let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
        assert!(disposition.starts_with("attachment; "), "{disposition}");
    }
    // The drawer has the links of the first file.
    let path = format!("/drawers/{}", drawer.id);
    let shown = site.page(&path, &site.member).await;
    assert_eq!(
        shown
            .matches("/pdf\" target=\"_blank\" rel=\"noopener\"")
            .count(),
        1
    );
    assert!(shown.contains("aria-label=\"View Warranty.PDF in a new tab\""));
    assert!(shown.contains("aria-label=\"Download Warranty.PDF\""));
    assert_clean(&path, &shown);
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
    let pdf = upload(&site, &item, "Ion.pdf", PDF).await;
    let pdf = format!("/files/{}/pdf", pdf.id);
    let delete = |item: &Item| format!("{}{path}/delete", page(item));
    for cookie in [&site.member, &site.admin] {
        for path in [path.clone(), format!("{path}/image"), pdf.clone()] {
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
    assert_eq!(stored(&site), 2);
    for path in [&path, &pdf] {
        let stranger = site.get(path, "").await;
        assert!(location(&stranger).starts_with("/login"), "{path}");
        let kept = site.get(path, &site.owner).await;
        assert_eq!(kept.status(), StatusCode::OK, "{path}");
    }
}

/// An S3 server that has `content` under every key, and runs `sql` before it sends it.
async fn slow_storage(site: &Site, sql: &'static str, content: &'static [u8]) -> Storage {
    let db = site.family.db().clone();
    let answer = async move |method: Method| {
        if method == Method::GET {
            sqlx::query(sql).execute(&db).await.unwrap();
        }
        content
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().fallback(answer);
    tokio::spawn(async { axum::serve(listener, router).await });
    let config = config(&[
        ("MYDRAWERS_S3_ENDPOINT", &endpoint),
        ("MYDRAWERS_S3_BUCKET", "bucket"),
        ("MYDRAWERS_S3_ACCESS_KEY_ID", "id"),
        ("MYDRAWERS_S3_SECRET_ACCESS_KEY", "secret"),
    ]);
    Storage::s3(config.s3.unwrap()).unwrap()
}

#[tokio::test]
async fn access_that_ends_while_the_storage_answers_is_respected() {
    let disable = "UPDATE users SET disabled_at = 1 WHERE name = 'Ion'";
    for (sql, status) in [
        ("SELECT 1", StatusCode::OK),
        ("DELETE FROM drawer_members", StatusCode::NOT_FOUND),
        ("DELETE FROM sessions", StatusCode::FORBIDDEN),
        (disable, StatusCode::FORBIDDEN),
    ] {
        for (route, content) in [("", PNG), ("/image", PNG), ("/pdf", PDF)] {
            let mut site = Site::new().await;
            site.family.app.state.storage = Some(slow_storage(&site, sql, content).await);
            let (drawer, item) = books(&site, Private, "shelf").await;
            share_with(&site.family, &drawer.id, &[&site.family.member]).await;
            let file = upload(&site, &item, "Ion", content).await;
            let path = format!("/files/{}{route}", file.id);
            let answer = site.get(&path, &site.member).await;
            assert_eq!(answer.status(), status, "{sql}: {route}");
            let body = axum::body::to_bytes(answer.into_body(), usize::MAX).await;
            let is_sent = body.unwrap() == content;
            assert_eq!(is_sent, status == StatusCode::OK, "{sql}: {route}");
        }
    }
}

#[tokio::test]
async fn a_file_without_its_content_does_not_exist() {
    let site = site().await;
    let (_, item) = books(&site, Shared, "shelf").await;
    let id = upload(&site, &item, "Ion.png", PNG).await.id;
    let pdf = upload(&site, &item, "Ion.pdf", PDF).await.id;
    let storage = site.family.app.state.storage.as_ref().unwrap();
    for id in [&id, &pdf] {
        storage.delete(&format!("files/{id}")).await.unwrap();
    }
    let paths = [
        format!("/files/{id}"),
        format!("/files/{id}/image"),
        format!("/files/{pdf}/pdf"),
    ];
    // Then as if it was still on its way.
    for sql in ["SELECT 1", "UPDATE drawer_files SET stored_at = NULL"] {
        site.family.app.execute(sql).await;
        for path in &paths {
            let missing = site.get(path, &site.owner).await;
            assert_eq!(missing.status(), StatusCode::NOT_FOUND, "{sql}: {path}");
        }
    }
    let shown = site.page(&page(&item), &site.owner).await;
    assert!(shown.contains("There are no files."));
}

#[tokio::test]
async fn only_deleting_forever_empties_the_storage() {
    let site = site().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let file = upload(&site, &item, "Ion.epub", b"book").await;
    upload(&site, &item, "Ion.png", PNG).await;
    let pdf = upload(&site, &item, "Ion.pdf", PDF).await;
    let pdf = format!("/files/{}/pdf", pdf.id);
    let form = format!("{}/files/{}/delete", page(&item), file.id);
    let shown = site.page(&page(&item), &site.member).await;
    assert!(shown.contains(&format!("action=\"{form}\"")));
    assert_eq!(site.submit(&form, &site.member, &[]).await, page(&item));
    assert_eq!(stored(&site), 2);

    // In the trash, the other files are only kept.
    let files = files::list_for_item(site.family.db(), &site.family.owner, &item.id).await;
    let picture = format!("/files/{}", files.unwrap()[0].id);
    let move_to_trash = format!("{}/trash", page(&item));
    site.submit(&move_to_trash, &site.member, &[]).await;
    for cookie in [&site.owner, &site.member] {
        for path in [picture.clone(), format!("{picture}/image"), pdf.clone()] {
            let gone = site.get(&path, cookie).await;
            assert_eq!(gone.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
    assert_eq!(stored(&site), 2);
    let form = format!("{}/delete", page(&item));
    site.submit(&form, &site.owner, &[]).await;
    assert_eq!(stored(&site), 0);

    // More than one sweep takes.
    let path = format!("/drawers/{}", drawer.id);
    let file: (&str, &[u8]) = ("Ion.epub", b"book");
    for files in [&[file; 20][..], &[file; 5]] {
        let sent = send(&site, &format!("{path}/files"), &site.owner, files).await;
        assert_eq!(sent.status(), StatusCode::SEE_OTHER);
    }
    assert_eq!(stored(&site), 25);
    site.submit(&format!("{path}/trash"), &site.owner, &[])
        .await;
    assert_eq!(stored(&site), 25);
    let form = format!("{path}/delete");
    site.submit(&form, &site.owner, &[]).await;
    assert_eq!(stored(&site), 0);
    let known = site.family.app.number("SELECT COUNT(*) FROM drawer_files");
    assert_eq!(known.await, 0);
}

#[tokio::test]
async fn a_drawer_in_the_trash_hides_the_files_of_its_active_items() {
    let site = site().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let file = upload(&site, &item, "Ion.png", PNG).await;
    let pdf = upload(&site, &item, "Ion.pdf", PDF).await;
    let paths = [
        format!("/files/{}", file.id),
        format!("/files/{}/image", file.id),
        format!("/files/{}/pdf", pdf.id),
    ];
    let move_to_trash = format!("/drawers/{}/trash", drawer.id);
    site.submit(&move_to_trash, &site.owner, &[]).await;
    for cookie in [&site.owner, &site.member] {
        for path in &paths {
            let gone = site.get(path, cookie).await;
            assert_eq!(gone.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
}

#[tokio::test]
async fn hostile_names_are_shown_as_text() {
    let site = site().await;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    // As browsers send quotes.
    let name = HOSTILE.replace('"', "%22").replace('/', "");
    for (name, content) in [
        (&*format!("{name}.pdf"), PDF),
        (&*format!("{name}.png"), PNG),
    ] {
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

//! How many files of browsers the server has in memory at once.

use std::{pin::pin, time::Duration};

use axum::body::to_bytes;
use tokio::{
    net::TcpStream,
    time::{Instant, pause, resume, timeout},
};

use super::*;
use crate::common::text;

/// Enough for a request to reach the slots.
const BRIEF: Duration = Duration::from_millis(500);
const BUSY: &str = "The server is busy with other files.";

#[tokio::test]
async fn at_most_4_uploads_arrive_at_once() {
    let site = site().await;
    let app = &site.family.app;
    let (drawer, item) = books(&site, Shared, "shelf").await;
    let item = format!("{}/files", page(&item));
    let drawer = format!("/drawers/{}/files", drawer.id);
    let body = form(&[("Emma.epub", b"book")]);
    let server = slow::serve(app).await;
    let mut uploads = Vec::new();
    for path in [&item, &drawer, &item, &drawer] {
        let headers = headers(path, &site.owner);
        uploads.push(slow::send_headers_to(server, &headers, body.len()).await);
    }
    // Apps still have all their slots, and with those taken too, browsers keep their own.
    let _apps = app.state.upload_slots.try_acquire_many(4).unwrap();

    // The bodies of these never come, and the server does not ask for them with a 100.
    for path in [&item, &drawer] {
        let fifth = headers(path, &site.member);
        let busy = response(slow::start_at(server, &fifth, body.len()).await).await;
        assert!(busy.starts_with("HTTP/1.1 503 "), "{busy}");
        assert!(busy.contains("\r\nretry-after: 10\r\n"), "{busy}");
        assert!(busy.contains(BUSY), "{busy}");
        // A stranger does not learn that the server is busy.
        let stranger = headers(path, "");
        let refused = response(slow::start_at(server, &stranger, body.len()).await).await;
        assert!(refused.contains("location: /login\r\n"), "{refused}");
    }
    let known = app.number("SELECT COUNT(*) FROM drawer_files").await;
    assert_eq!((known, stored(&site)), (0, 0));

    let finish = async |mut upload: TcpStream| {
        upload.write_all(&body).await.unwrap();
        let answer = response(upload).await;
        assert!(answer.starts_with("HTTP/1.1 303 "), "{answer}");
    };
    finish(uploads.remove(0)).await;
    let fifth = headers(&item, &site.member);
    uploads.push(slow::send_headers_to(server, &fifth, body.len()).await);
    for upload in uploads {
        finish(upload).await;
    }
    assert_eq!(stored(&site), 5);
}

#[tokio::test]
async fn the_13th_download_waits_until_a_content_is_gone() {
    let site = site().await;
    let (_, item) = books(&site, Shared, "shelf").await;
    let picture = upload(&site, &item, "Ion.png", PNG).await.id;
    let pdf = upload(&site, &item, "Ion.pdf", PDF).await.id;
    let picture = format!("/files/{picture}");
    let paths = [
        picture.clone(),
        format!("{picture}/image"),
        format!("/files/{pdf}/pdf"),
    ];
    let mut held = Vec::new();
    for path in paths.iter().cycle().take(12) {
        let answer = site.get(path, &site.owner).await;
        assert_eq!(answer.status(), StatusCode::OK, "{path}");
        held.push(answer);
    }

    let mut next = pin!(site.get(&picture, &site.member));
    assert!(timeout(BRIEF, &mut next).await.is_err());
    held.pop();
    let answer = next.await;
    assert_eq!(answer.status(), StatusCode::OK);

    for path in &paths {
        let mut next = pin!(site.get(path, &site.member));
        assert!(timeout(BRIEF, &mut next).await.is_err(), "{path}");
        // From now on the clock jumps to the next timer whenever there is nothing else to do.
        pause();
        let asked = Instant::now();
        let busy = next.await;
        let waited = asked.elapsed();
        // The database must not see the clock jump.
        resume();
        assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert_eq!(busy.headers()[header::RETRY_AFTER], "10", "{path}");
        assert!(text(busy).await.contains(BUSY), "{path}");
        assert!(waited > Duration::from_secs(29), "{path}: {waited:?}");
    }

    let content = to_bytes(answer.into_body(), 1000).await.unwrap();
    assert_eq!(content, PNG);
    drop((content, held));
    let slots = &site.family.app.state.browser_slots.downloads;
    assert_eq!(slots.available_permits(), 12);
}

#[tokio::test]
async fn signing_out_while_waiting_for_a_slot_ends_the_download() {
    let site = site().await;
    let (_, item) = books(&site, Shared, "shelf").await;
    let file = upload(&site, &item, "Ion.png", PNG).await;
    let path = format!("/files/{}", file.id);
    let slots = &site.family.app.state.browser_slots.downloads;
    let taken = slots.try_acquire_many(12).unwrap();
    let mut waiting = pin!(site.get(&path, &site.member));
    assert!(timeout(BRIEF, &mut waiting).await.is_err());

    let (_, token) = site.member.split_once('=').unwrap();
    session::delete(site.family.db(), token).await.unwrap();
    drop(taken);
    assert_eq!(waiting.await.status(), StatusCode::FORBIDDEN);
}

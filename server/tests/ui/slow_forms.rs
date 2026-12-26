use mydrawers::{auth::session, notes::folders};
use tokio::{io::AsyncWriteExt, net::TcpStream};

use crate::{
    common::slow::{response, send_headers},
    site::Site,
};

async fn start(site: &Site, path: &str, body: &str) -> TcpStream {
    let cookie = &site.owner;
    let headers = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:8080\r\nCookie: {cookie}\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Type: application/x-www-form-urlencoded\r\n"
    );
    send_headers(&site.family.app, &headers, body.len()).await
}

#[tokio::test]
async fn signing_out_before_the_body_arrives_saves_nothing() {
    let site = Site::new().await;
    let family = &site.family;
    // The editor reads its form with a limit of its own.
    let forms = [
        ("/notes/new", "title=Late&tags=&content=text&folder="),
        ("/folders", "name=Late&parent="),
    ];
    for (path, body) in forms {
        let mut stream = start(&site, path, body).await;
        stream.write_all(body.as_bytes()).await.unwrap();
        let accepted = response(stream).await;
        assert!(accepted.starts_with("HTTP/1.1 303 "), "{accepted}");
        assert!(!accepted.contains("location: /login"), "{accepted}");
    }

    let mut waiting = Vec::new();
    for (path, body) in forms {
        waiting.push((start(&site, path, body).await, body));
    }
    let (_, token) = site.owner.split_once('=').unwrap();
    session::delete(family.db(), token).await.unwrap();
    for (mut stream, body) in waiting {
        stream.write_all(body.as_bytes()).await.unwrap();
        let refused = response(stream).await;
        assert!(refused.contains("location: /login"), "{refused}");
    }
    let notes = family.app.number("SELECT COUNT(*) FROM notes").await;
    let folders = folders::list(family.db(), &family.owner).await.unwrap();
    assert_eq!((notes, folders.len()), (1, 1));
}

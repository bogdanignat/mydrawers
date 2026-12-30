use mydrawers::{auth::session, drawers::model::Visibility::Private, notes::folders};
use tokio::{io::AsyncWriteExt, net::TcpStream};

use crate::{
    common::slow::{self, response, send_headers},
    drawers::books,
    site::Site,
};

fn headers(path: &str, cookie: &str) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:8080\r\nCookie: {cookie}\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Type: application/x-www-form-urlencoded\r\n"
    )
}

async fn start(site: &Site, path: &str, body: &str) -> TcpStream {
    let headers = headers(path, &site.owner);
    send_headers(&site.family.app, &headers, body.len()).await
}

#[tokio::test]
async fn long_forms_do_not_wait_for_the_text_of_strangers() {
    let site = Site::new().await;
    for path in ["/notes/new", "/notes/x/edit", "/drawers/x/items/x/comments"] {
        // The body never comes: waiting for it would end in a 408.
        let stream = slow::start(&site.family.app, &headers(path, ""), 100).await;
        let refused = response(stream).await;
        assert!(refused.starts_with("HTTP/1.1 303 "), "{refused}");
        assert!(refused.contains("location: /login\r\n"), "{refused}");
    }
}

#[tokio::test]
async fn signing_out_before_the_body_arrives_saves_nothing() {
    let site = Site::new().await;
    let family = &site.family;
    let (drawer, item) = books(&site, Private, "list").await;
    let comments = format!("/drawers/{}/items/{}/comments", drawer.id, item.id);
    // The editor and the comments read their forms with limits of their own.
    let forms = [
        ("/notes/new", "title=Late&tags=&content=text&folder="),
        ("/folders", "name=Late&parent="),
        (&*comments, "text=Late"),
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
    let comments = "SELECT COUNT(*) FROM drawer_comments";
    let comments = family.app.number(comments).await;
    assert_eq!((notes, folders.len(), comments), (1, 1, 1));
}

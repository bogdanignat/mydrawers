//! The list in the settings, where users disconnect their apps.

use axum::http::{StatusCode, header};
use mydrawers::{
    auth::{
        extract::AdminUser,
        member::{Change, change},
        session,
    },
    repo::users::{self, Role, User},
};

use crate::{
    common::{form_as, location, text},
    connection::Connection,
};

async fn page(connection: &Connection) -> String {
    text(connection.app.get("/connect", &connection.session).await).await
}

/// The forms that disconnect the apps on the page.
fn forms(page: &str) -> Vec<String> {
    let forms = page.split("action=\"").skip(1);
    let forms = forms.filter_map(|form| form.split('"').next());
    let forms = forms.filter(|action| action.starts_with("/connect/apps/"));
    forms.map(str::to_owned).collect()
}

/// A second admin and the cookie of their session.
async fn maria(connection: &Connection) -> (AdminUser, String) {
    let db = &connection.app.state.db;
    let email = "maria@example.com".to_owned();
    let id = users::insert(db, &email, "Maria", Role::Admin, Some("hash"), None);
    let id = id.await.unwrap();
    let session = session::create(db, &id, None).await.unwrap().unwrap();
    let maria = AdminUser(User {
        id,
        email,
        name: "Maria".to_owned(),
        role: Role::Admin,
    });
    (maria, format!("mydrawers_session={}", session.expose()))
}

#[tokio::test]
async fn user_sees_and_disconnects_the_own_apps() {
    let connection = Connection::new().await;
    let empty = page(&connection).await;
    assert!(empty.contains("You have not connected any app"));
    let (first, first_refresh) = connection.connect().await;
    let (second, _) = connection.connect().await;
    assert!(connection.is_accepted(&second).await);

    let listed = page(&connection).await;
    assert_eq!(listed.matches(">App</p>").count(), 2);
    assert_eq!(listed.matches("read and write</span>").count(), 2);
    assert_eq!(listed.matches("<span>connected <time").count(), 2);
    assert_eq!(listed.matches("last used <time").count(), 1);
    assert_eq!(listed.matches("never used").count(), 1);

    // The newest comes first.
    let [_, oldest] = &forms(&listed)[..] else {
        panic!("{listed}");
    };
    let app = &connection.app;
    let disconnected = app.post_as(&connection.session, oldest, &[]).await;
    assert_eq!(location(&disconnected), "/connect");
    assert!(!connection.is_accepted(&first).await);
    let (status, _) = connection.refresh(&first_refresh).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(connection.is_accepted(&second).await);
    assert_eq!(forms(&page(&connection).await).len(), 1);
    let again = app.post_as(&connection.session, oldest, &[]).await;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn nobody_else_disconnects_an_app() {
    let connection = Connection::new().await;
    let app = &connection.app;
    let (access, _) = connection.connect().await;
    let path = &forms(&page(&connection).await)[0];

    let (_, other) = maria(&connection).await;
    let page = text(app.get("/connect", &other).await).await;
    assert!(forms(&page).is_empty());
    let refused = app.post_as(&other, path, &[]).await;
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    assert_eq!(location(&app.post(path, &[]).await), "/login");
    let mut foreign = form_as(&connection.session, path, &[]);
    let site = "cross-site".parse().unwrap();
    foreign.headers_mut().insert("sec-fetch-site", site);
    assert_eq!(app.send(foreign).await.status(), StatusCode::FORBIDDEN);
    let read = app.get(path, &connection.session).await;
    assert_eq!(read.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert!(!read.headers().contains_key(header::LOCATION));
    assert!(connection.is_accepted(&access).await);
}

#[tokio::test]
async fn deactivation_disconnects_the_apps_for_good() {
    let connection = Connection::new().await;
    let db = &connection.app.state.db;
    let (access, refresh) = connection.connect().await;
    let (maria, _) = maria(&connection).await;
    for wanted in [Change::Disable, Change::Enable] {
        let changed = change(db, &maria, &connection.app.user_id, wanted).await;
        assert_eq!(changed.unwrap(), Ok(()));
        assert!(!connection.is_accepted(&access).await);
        let (status, _) = connection.refresh(&refresh).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(connection.grants().await, 0);
    }
}

//! The real router on a temporary database file.
#![allow(dead_code)] // Every test binary uses only some of these helpers.

pub mod drawers;
pub mod family;
pub mod log;
pub mod mcp;
pub mod process;
pub mod slow;

use std::{
    env::VarError,
    net::SocketAddr,
    sync::{Arc, OnceLock},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{Request, header},
    response::Response,
};
use mydrawers::{
    AppState, app,
    auth::{extract::AdminUser, invite, password},
    config::Config,
    db,
    drawers::files,
    oauth::fetch::FetchError,
    outbound::{Failure, download::DownloadError},
    repo::users::{self, Role, User},
};
use tempfile::TempDir;
use tokio::time::sleep;
use tower::ServiceExt;
use url::form_urlencoded::Serializer;

pub const EMAIL: &str = "ana@example.com";
pub const PASSWORD: &str = "correct horse battery";
pub const HTTPS: &[(&str, &str)] = &[
    ("MYDRAWERS_PUBLIC_URL", "https://notes.example.com"),
    ("MYDRAWERS_CLIENT_IP_HEADER", "none"),
];

pub struct TestApp {
    pub state: AppState,
    pub user_id: String,
    /// Built at the first request; until then a test can still change `state`.
    router: OnceLock<Router>,
    _directory: TempDir,
}

pub fn config(vars: &[(&str, &str)]) -> Config {
    Config::from_env(|name| {
        let var = vars.iter().find(|(key, _)| *key == name);
        var.map(|(_, value)| value.to_string())
            .ok_or(VarError::NotPresent)
    })
    .unwrap()
}

impl TestApp {
    pub async fn without_users(vars: &[(&str, &str)]) -> Self {
        log::want_everything();
        let directory = tempfile::tempdir().unwrap();
        let db = db::open(&directory.path().join("test.db")).await.unwrap();
        Self {
            state: AppState {
                config: Arc::new(config(vars)),
                db,
                // No test depends on the internet.
                fetch_document: Arc::new(|_| Box::pin(async { Err(FetchError::Unavailable) })),
                post_webhook: Arc::new(|_| Box::pin(async { Err(Failure::Unreachable) })),
                download_file: Arc::new(|_| Box::pin(async { Err(DownloadError::Unavailable) })),
                upload_slots: files::slots_for_apps(),
                browser_slots: files::slots_for_browsers(),
                storage: None,
            },
            user_id: String::new(),
            router: OnceLock::new(),
            _directory: directory,
        }
    }

    /// With one admin who signs in with `EMAIL` and `PASSWORD`.
    pub async fn with(vars: &[(&str, &str)]) -> Self {
        let mut app = Self::without_users(vars).await;
        let hash = password::hash(PASSWORD).await.unwrap();
        app.user_id = users::insert(
            &app.state.db,
            EMAIL,
            "Ana <3",
            Role::Admin,
            Some(&hash),
            None,
        )
        .await
        .unwrap();
        app
    }

    pub async fn new() -> Self {
        Self::with(&[]).await
    }

    pub async fn send(&self, mut request: Request<Body>) -> Response {
        if request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .is_none()
        {
            let peer = SocketAddr::from(([192, 0, 2, 1], 50000));
            request.extensions_mut().insert(ConnectInfo(peer));
        }
        let router = self.router.get_or_init(|| app(self.state.clone()));
        router.clone().oneshot(request).await.unwrap()
    }

    pub async fn get(&self, path: &str, cookie: &str) -> Response {
        let request = Request::get(path).header(header::COOKIE, cookie);
        self.send(request.body(Body::empty()).unwrap()).await
    }

    pub async fn post(&self, path: &str, fields: &[(&str, &str)]) -> Response {
        self.send(form(path, fields)).await
    }

    pub async fn post_as(&self, cookie: &str, path: &str, fields: &[(&str, &str)]) -> Response {
        self.send(form_as(cookie, path, fields)).await
    }

    /// Sends a form and runs `sql` after its user was let in, while the form waits to write. A slow
    /// machine can only make it run before that, when the user is refused anyway.
    pub async fn post_overtaken(
        &self,
        cookie: &str,
        path: &str,
        fields: &[(&str, &str)],
        sql: &'static str,
    ) -> Response {
        let mut tx = db::begin_write(&self.state.db).await.unwrap();
        let overtake = async {
            sleep(Duration::from_millis(500)).await;
            sqlx::query(sql).execute(&mut *tx).await.unwrap();
            tx.commit().await.unwrap();
        };
        tokio::join!(self.post_as(cookie, path, fields), overtake).0
    }

    pub async fn login(&self, email: &str, password: &str) -> Response {
        self.post("/login", &[("email", email), ("password", password)])
            .await
    }

    /// Signs in and returns the `name=value` part of the session cookie.
    pub async fn session(&self) -> String {
        cookie(&self.login(EMAIL, PASSWORD).await)
    }

    /// The first user, as an admin route would receive it.
    pub fn admin(&self) -> AdminUser {
        AdminUser(User {
            id: self.user_id.clone(),
            email: EMAIL.to_owned(),
            name: "Ana".to_owned(),
            role: Role::Admin,
        })
    }

    /// Returns the token of a new invitation for a member.
    pub async fn invite(&self, email: &str) -> String {
        let created = invite::create(&self.state.db, &self.admin(), email, Role::Member).await;
        created.unwrap().unwrap().expose().to_owned()
    }

    pub async fn execute(&self, sql: &'static str) {
        sqlx::query(sql).execute(&self.state.db).await.unwrap();
    }

    pub async fn number(&self, sql: &'static str) -> i64 {
        let query = sqlx::query_scalar(sql);
        query.fetch_one(&self.state.db).await.unwrap()
    }
}

/// A form sent by the app's own page.
pub fn form(path: &str, fields: &[(&str, &str)]) -> Request<Body> {
    let body = Serializer::new(String::new()).extend_pairs(fields).finish();
    Request::post(path)
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body.into())
        .unwrap()
}

pub fn form_as(cookie: &str, path: &str, fields: &[(&str, &str)]) -> Request<Body> {
    let mut request = form(path, fields);
    let cookie = cookie.parse().unwrap();
    request.headers_mut().insert(header::COOKIE, cookie);
    request
}

/// The `name=value` part of the first cookie that the response sets.
pub fn cookie(response: &Response) -> String {
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    cookie.split(';').next().unwrap().to_owned()
}

pub fn location(response: &Response) -> &str {
    response.headers()[header::LOCATION].to_str().unwrap()
}

pub async fn text(response: Response) -> String {
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

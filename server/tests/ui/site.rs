//! The family in front of a browser.

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use mydrawers::{
    auth::session,
    notes::model::{Actor, Note, Visibility},
};

use crate::common::{family::Family, form, location, text};

pub struct Site {
    pub family: Family,
    pub owner: String,
    pub member: String,
    pub admin: String,
}

impl Site {
    pub async fn new() -> Self {
        let family = Family::new().await;
        Self {
            owner: sign_in(&family, &family.owner).await,
            member: sign_in(&family, &family.member).await,
            admin: sign_in(&family, &family.admin).await,
            family,
        }
    }

    pub async fn shared(&self) -> Note {
        let note = self.family.note("Recipe", "Soup", Visibility::Shared);
        note.await
    }

    pub async fn private(&self) -> Note {
        let note = self.family.note("Diary", "Secret", Visibility::Private);
        note.await
    }

    pub async fn get(&self, path: &str, cookie: &str) -> Response {
        self.family.app.get(path, cookie).await
    }

    pub async fn post(&self, path: &str, cookie: &str, fields: &[(&str, &str)]) -> Response {
        let mut request = form(path, fields);
        let cookie = cookie.parse().unwrap();
        request.headers_mut().insert(header::COOKIE, cookie);
        self.family.app.send(request).await
    }

    /// As HTMX asks for it, from the page at `current`.
    pub async fn get_htmx(&self, path: &str, cookie: &str, current: &str) -> Response {
        let request = Request::get(path)
            .header(header::COOKIE, cookie)
            .header("hx-request", "true")
            .header("hx-current-url", current);
        self.family
            .app
            .send(request.body(Body::empty()).unwrap())
            .await
    }

    /// The HTML of a page that has to exist.
    pub async fn page(&self, path: &str, cookie: &str) -> String {
        let response = self.get(path, cookie).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        text(response).await
    }

    /// Sends a form that has to be accepted. Returns where it leads.
    pub async fn submit(&self, path: &str, cookie: &str, fields: &[(&str, &str)]) -> String {
        let response = self.post(path, cookie, fields).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        location(&response).to_owned()
    }
}

async fn sign_in(family: &Family, actor: &Actor) -> String {
    let token = session::create(family.db(), &actor.user.id, None).await;
    format!("mydrawers_session={}", token.unwrap().unwrap().expose())
}

pub const EDIT: [(&str, &str); 3] = [("title", "New"), ("tags", ""), ("content", "New")];

/// Every address that shows something of a note, for the note `id`.
pub fn note_pages(id: &str) -> Vec<String> {
    let pages = ["", "/edit", "/history", "/history/1", "/download"];
    pages.map(|page| format!("/notes/{id}{page}")).to_vec()
}

/// Every form that changes a note, with valid fields for its current `version`.
pub fn note_forms<'a>(id: &str, version: &'a str) -> Vec<(String, Vec<(&'static str, &'a str)>)> {
    let version = ("expected_version", version);
    let mut forms = vec![
        (
            format!("/notes/{id}/edit"),
            [&EDIT[..], &[version]].concat(),
        ),
        (format!("/notes/{id}/move"), vec![("folder", "")]),
        (format!("/notes/{id}/history/1/restore"), vec![version]),
    ];
    for path in ["share", "unshare", "trash"] {
        forms.push((format!("/notes/{id}/{path}"), Vec::new()));
    }
    for path in ["restore", "delete"] {
        forms.push((format!("/trash/{id}/{path}"), Vec::new()));
    }
    forms
}

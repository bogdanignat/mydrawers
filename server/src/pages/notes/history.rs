use askama::Template;
use axum::{
    extract::{Form, State, rejection::FormRejection},
    response::Response,
};
use serde::Deserialize;

use super::{Segments, WebActor, links::NOTES, read::back_to};
use crate::{
    AppState,
    error::AppError,
    markdown::{self, SafeHtml},
    notes::{
        model::{NoteInfo, RevisionInfo},
        revisions, service,
    },
    pages::{render, shell::Shell},
};

#[derive(Template)]
#[template(path = "notes/history.html")]
struct HistoryPage {
    shell: Shell,
    note: NoteInfo,
    revisions: Vec<RevisionInfo>,
}

#[derive(Template)]
#[template(path = "notes/revision.html")]
struct RevisionPage {
    shell: Shell,
    note: NoteInfo,
    version: i64,
    title: String,
    content: SafeHtml,
}

pub async fn list(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    render(&HistoryPage {
        note: service::read(&state.db, &actor, &id).await?.info,
        revisions: revisions::list(&state.db, &actor, &id).await?,
        shell: Shell::open(&state, &actor.user, NOTES).await?,
    })
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((id, version)): Segments<(String, i64)>,
) -> Result<Response, AppError> {
    let note = service::read(&state.db, &actor, &id).await?.info;
    let revision = revisions::read(&state.db, &actor, &id, version).await?;
    render(&RevisionPage {
        shell: Shell::open(&state, &actor.user, NOTES).await?,
        note,
        version,
        title: revision.title,
        content: markdown::render_in_background(revision.content_md).await?,
    })
}

#[derive(Deserialize)]
pub struct RestoreForm {
    expected_version: i64,
}

pub async fn restore(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments((id, version)): Segments<(String, i64)>,
    form: Result<Form<RestoreForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let expected = form.expected_version;
    let note = revisions::restore(&state.db, &actor, &id, version, expected).await?;
    Ok(back_to(&note.info))
}

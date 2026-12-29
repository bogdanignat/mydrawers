use askama::Template;
use axum::{
    extract::State,
    response::{IntoResponse, Redirect, Response},
};

use super::{Segments, WebActor, allows, links::NOTES, read::back_to};
use crate::{
    AppState,
    error::AppError,
    notes::{
        access::Operation,
        model::{Actor, NoteInfo},
        trash,
    },
    pages::{render, shell::Shell},
};

const PATH: &str = "/trash";

#[derive(Template)]
#[template(path = "notes/trash.html")]
struct TrashPage {
    shell: Shell,
    actor: Actor,
    notes: Vec<NoteInfo>,
}

impl TrashPage {
    fn can_restore(&self, note: &NoteInfo) -> bool {
        allows(&self.actor, note, Operation::Restore)
    }

    fn can_purge(&self, note: &NoteInfo) -> bool {
        allows(&self.actor, note, Operation::Purge)
    }

    fn can_empty(&self) -> bool {
        self.notes.iter().any(|note| self.can_purge(note))
    }
}

pub async fn list(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
) -> Result<Response, AppError> {
    render(&TrashPage {
        shell: Shell::open(&state, &actor.user, PATH).await?,
        notes: trash::list(&state.db, &actor).await?,
        actor,
    })
}

pub async fn put(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    trash::put(&state.db, &actor, &id).await?;
    Ok(Redirect::to(NOTES).into_response())
}

pub async fn restore(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    let note = trash::restore(&state.db, &actor, &id).await?;
    Ok(back_to(&note.info))
}

pub async fn purge(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    trash::purge(&state.db, &actor, &id).await?;
    Ok(Redirect::to(PATH).into_response())
}

pub async fn empty(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
) -> Result<Response, AppError> {
    trash::empty(&state.db, &actor).await?;
    Ok(Redirect::to(PATH).into_response())
}

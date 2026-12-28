//! The pages of the Tasks module. They show the lists and mark their tasks as done or not; every
//! other change is made from the AI apps.

mod check;
pub mod words;

use askama::Template;
use axum::{
    Router,
    extract::{Query, State, rejection::QueryRejection},
    response::Response,
    routing::{get, post},
};
use serde::Deserialize;

use super::{Segments, WebActor, render, shell::Shell};
use crate::{
    AppState,
    error::AppError,
    notes::cursor::Cursor,
    tasks::{
        Error, access, lists,
        model::{Actor, List, Status, Task, TaskFilter, TaskPage},
        service,
    },
};

const PATH: &str = "/lists";
const PAGE: u32 = 50;
const LAST_DONE: u32 = 20;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(PATH, get(all))
        .route("/lists/{id}", get(show))
        .route("/tasks/{id}/complete", post(check::complete))
        .route("/tasks/{id}/reopen", post(check::reopen))
}

#[derive(Template)]
#[template(path = "tasks/lists.html")]
struct ListsPage {
    shell: Shell,
    lists: Vec<List>,
}

async fn all(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
) -> Result<Response, AppError> {
    render(&ListsPage {
        shell: Shell::open(&state, &actor.user, PATH).await?,
        lists: lists::list(&state.db, &actor, false).await?,
    })
}

#[derive(Template)]
#[template(path = "tasks/list.html")]
struct ListPage {
    shell: Shell,
    list: List,
    open: Vec<Task>,
    /// Only after the last open task.
    done: Vec<Task>,
    /// Whether there are more done tasks than the page shows.
    more_done: bool,
    /// Where this page starts, so that marking a task leads back to it.
    cursor: Option<String>,
    /// The first page, when this is another one.
    newest: Option<String>,
    older: Option<String>,
}

#[derive(Deserialize)]
struct ListQuery {
    cursor: Option<String>,
}

async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) = query?;
    let cursor = query.cursor.as_deref().map(str::parse::<Cursor>);
    page(&state, &actor, &id, cursor.transpose()?).await
}

async fn page(
    state: &AppState,
    actor: &Actor,
    id: &str,
    cursor: Option<Cursor>,
) -> Result<Response, AppError> {
    let list = access::find_list(&state.db, actor, id).await?;
    let open = tasks(state, actor, id, Status::Open, cursor.as_ref(), PAGE).await?;
    let done = match open.next {
        None => tasks(state, actor, id, Status::Done, None, LAST_DONE).await?,
        Some(_) => TaskPage {
            tasks: Vec::new(),
            next: None,
        },
    };
    let first_page = format!("{PATH}/{}", list.id);
    render(&ListPage {
        shell: Shell::open(state, &actor.user, PATH).await?,
        list,
        open: open.tasks,
        done: done.tasks,
        more_done: done.next.is_some(),
        older: open.next.map(|next| format!("{first_page}?cursor={next}")),
        cursor: cursor.as_ref().map(Cursor::to_string),
        newest: cursor.map(|_| first_page),
    })
}

async fn tasks(
    state: &AppState,
    actor: &Actor,
    list_id: &str,
    status: Status,
    cursor: Option<&Cursor>,
    limit: u32,
) -> Result<TaskPage, Error> {
    let filter = TaskFilter {
        list_id: Some(list_id.to_owned()),
        status,
        ..TaskFilter::default()
    };
    service::list(&state.db, actor, filter, cursor, limit).await
}

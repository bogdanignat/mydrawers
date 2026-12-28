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
use url::form_urlencoded::Serializer;

use super::{Segments, WebActor, render, shell::Shell};
use crate::{
    AppState,
    error::AppError,
    notes::cursor::Cursor,
    tasks::{
        access, lists,
        model::{Actor, List, ListKind, Status, Task, TaskFilter, TaskPage, Visibility},
        service,
    },
};

const TODOS: &str = "/todos";
const LISTS: &str = "/lists";
const PAGE: u32 = 50;
const LAST_DONE: u32 = 20;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(TODOS, get(todos))
        .route(LISTS, get(checklists))
        .route("/lists/{id}", get(show))
        .route("/tasks/{id}/complete", post(check::complete))
        .route("/tasks/{id}/reopen", post(check::reopen))
}

#[derive(Template)]
#[template(path = "tasks/lists.html")]
struct ListsPage {
    shell: Shell,
    heading: &'static str,
    /// What the page says when it has no lists.
    nothing: &'static str,
    active: Vec<List>,
    done: Vec<List>,
}

async fn todos(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
) -> Result<Response, AppError> {
    index(&state, &actor, ListKind::Todo).await
}

async fn checklists(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
) -> Result<Response, AppError> {
    index(&state, &actor, ListKind::Checklist).await
}

async fn index(state: &AppState, actor: &Actor, kind: ListKind) -> Result<Response, AppError> {
    let (heading, nothing) = match kind {
        ListKind::Todo => (
            "To-dos",
            "There are no to-do lists here. Create one from your AI app.",
        ),
        ListKind::Checklist => (
            "Lists",
            "There are no checklists here. Create one from your AI app, or ask your AI to change \
             an existing list to a checklist.",
        ),
    };
    let mut lists = lists::list(&state.db, actor, false).await?;
    lists.retain(|list| list.kind == kind);
    let (done, active) = lists.into_iter().partition(List::is_done);
    render(&ListsPage {
        shell: Shell::open(state, &actor.user, index_path(kind)).await?,
        heading,
        nothing,
        active,
        done,
    })
}

/// The page that shows the lists of this kind.
fn index_path(kind: ListKind) -> &'static str {
    match kind {
        ListKind::Todo => TODOS,
        ListKind::Checklist => LISTS,
    }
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
    /// Whether only the tasks assigned to the user are shown.
    mine: bool,
    /// Where this page starts, so that marking a task leads back to it.
    cursor: Option<String>,
    /// The first page, when this is another one.
    newest: Option<String>,
    older: Option<String>,
}

#[derive(Deserialize)]
struct ListQuery {
    cursor: Option<String>,
    mine: Option<String>,
}

async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) = query?;
    let cursor = query.cursor.as_deref().map(str::parse::<Cursor>);
    let mine = query.mine.as_deref() == Some("1");
    page(&state, &actor, &id, cursor.transpose()?, mine).await
}

async fn page(
    state: &AppState,
    actor: &Actor,
    id: &str,
    cursor: Option<Cursor>,
    mine: bool,
) -> Result<Response, AppError> {
    let db = &state.db;
    let list = access::find_list(db, actor, id).await?;
    // Private lists have no filter.
    let mine = mine && list.visibility == Visibility::Shared;
    let filter = |status| TaskFilter {
        list_id: Some(id.to_owned()),
        status,
        assigned_to_me: mine,
        ..TaskFilter::default()
    };
    let open = service::list(db, actor, filter(Status::Open), cursor.as_ref(), PAGE).await?;
    let done = match open.next {
        None => service::list(db, actor, filter(Status::Done), None, LAST_DONE).await?,
        Some(_) => TaskPage {
            tasks: Vec::new(),
            next: None,
        },
    };
    render(&ListPage {
        shell: Shell::open(state, &actor.user, index_path(list.kind)).await?,
        list,
        open: open.tasks,
        done: done.tasks,
        more_done: done.next.is_some(),
        mine,
        older: open.next.map(|next| address(id, Some(&next), mine)),
        cursor: cursor.as_ref().map(Cursor::to_string),
        newest: cursor.map(|_| address(id, None, mine)),
    })
}

/// Where a list is shown, from the task after `cursor`.
fn address(list_id: &str, cursor: Option<&Cursor>, mine: bool) -> String {
    let query = Serializer::new(String::new())
        .extend_pairs(cursor.map(|cursor| ("cursor", cursor.to_string())))
        .extend_pairs(mine.then_some(("mine", "1")))
        .finish();
    let list = format!("{LISTS}/{list_id}");
    match query.as_str() {
        "" => list,
        _ => format!("{list}?{query}"),
    }
}

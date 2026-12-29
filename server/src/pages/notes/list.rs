use askama::Template;
use axum::{
    extract::{Query, State, rejection::QueryRejection},
    response::Response,
};
use serde::Deserialize;

use super::{WebActor, folder_rows, folder_tree::FolderRow, links};
use crate::{
    AppState,
    error::AppError,
    notes::{
        cursor::Cursor,
        model::{Listed, NoteFilter, NoteInfo, TagCount},
        service,
    },
    pages::{render, shell::Shell},
};

const PAGE: u32 = 30;

#[derive(Template)]
#[template(path = "notes/list.html")]
struct ListPage {
    shell: Shell,
    folders: Vec<FolderRow>,
    tags: Vec<TagCount>,
    heading: String,
    folder_id: Option<String>,
    notes: Vec<NoteInfo>,
    /// The first page, when this is another one.
    newest: Option<String>,
    older: Option<String>,
}

#[derive(Deserialize)]
pub struct ListQuery {
    folder: Option<String>,
    tag: Option<String>,
    shared: Option<String>,
    cursor: Option<String>,
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) = query?;
    let filters = [
        ("folder", query.folder.as_deref()),
        ("tag", query.tag.as_deref()),
        ("shared", query.shared.as_deref()),
    ];
    let filters = filters.into_iter();
    let filters: Vec<_> = filters
        .filter_map(|(name, value)| Some((name, value?)))
        .collect();
    let first_page = links::list(filters.iter().copied());

    let folders = folder_rows(&state.db, &actor).await?;
    let heading = match (&query.folder, &query.tag, &query.shared) {
        (Some(id), ..) => {
            let folder = folders.iter().find(|folder| folder.id == *id);
            folder.ok_or(AppError::NotFound)?.path.clone()
        }
        (None, Some(tag), _) => format!("#{tag}"),
        (None, None, Some(_)) => "Shared".to_owned(),
        (None, None, None) => "All notes".to_owned(),
    };

    let cursor = query.cursor.as_deref().map(str::parse::<Cursor>);
    let cursor = cursor.transpose()?;
    let filter = NoteFilter {
        folder_id: query.folder.clone(),
        tag: query.tag.clone(),
        listed: match query.shared {
            Some(_) => Listed::Shared,
            None => Listed::All,
        },
    };
    let page = service::list(&state.db, &actor, filter, cursor.as_ref(), PAGE).await?;
    let older = page.next.map(|next| {
        let next = next.to_string();
        links::list(filters.iter().copied().chain([("cursor", next.as_str())]))
    });
    render(&ListPage {
        shell: Shell::open(&state, &actor.user, &first_page).await?,
        folders,
        tags: service::tags(&state.db, &actor).await?,
        heading,
        folder_id: query.folder,
        notes: page.notes,
        newest: cursor.map(|_| first_page),
        older,
    })
}

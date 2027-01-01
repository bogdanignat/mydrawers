use std::collections::HashMap;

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
        folders::note_counts,
        model::{Listed, NoteFilter, NoteInfo, TagCount},
        service,
    },
    pages::{render, shell::Shell},
};

const PAGE: u32 = 30;
const ALL_NOTES: &str = "All notes";

#[derive(Template)]
#[template(path = "notes/list.html")]
struct ListPage {
    shell: Shell,
    /// Those directly in the open folder or, without one, at the top level.
    folders: Vec<FolderRow>,
    /// How many notes are in a folder, by its id.
    counts: HashMap<String, i64>,
    /// The address and the name of what the open folder is in.
    parent: Option<(String, String)>,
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

    let mut folders = folder_rows(&state.db, &actor).await?;
    let find = |id: &str| folders.iter().find(|folder| folder.id == id);
    let mut parent = None;
    let heading = match (&query.folder, &query.tag, &query.shared) {
        (Some(id), ..) => {
            let folder = find(id).ok_or(AppError::NotFound)?;
            parent = Some(match folder.parent_id.as_deref().and_then(find) {
                Some(parent) => (links::folder(&parent.id), parent.name.clone()),
                None => (links::NOTES.to_owned(), ALL_NOTES.to_owned()),
            });
            folder.path.clone()
        }
        (None, Some(tag), _) => format!("#{tag}"),
        (None, None, Some(_)) => "Shared".to_owned(),
        (None, None, None) => ALL_NOTES.to_owned(),
    };

    let cursor = query.cursor.as_deref().map(str::parse::<Cursor>);
    let cursor = cursor.transpose()?;
    let shows_folders = query.tag.is_none() && query.shared.is_none() && cursor.is_none();
    folders.retain(|folder| shows_folders && folder.parent_id == query.folder);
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
        counts: note_counts(&state.db, &actor).await?,
        parent,
        tags: service::tags(&state.db, &actor).await?,
        heading,
        folder_id: query.folder,
        notes: page.notes,
        newest: cursor.map(|_| first_page),
        older,
    })
}

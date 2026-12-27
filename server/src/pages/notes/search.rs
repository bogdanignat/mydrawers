use askama::Template;
use axum::{
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use url::Url;

use super::WebActor;
use crate::{
    AppState,
    error::AppError,
    notes::{
        Error,
        search::{SearchHit, search},
    },
    pages::{htmx, render, shell::Shell},
};

const LIMIT: u32 = 50;

#[derive(Template)]
#[template(path = "notes/search.html")]
struct SearchPage {
    shell: Shell,
    results: Results,
}

/// What HTMX puts in the current page while the user types.
#[derive(Template)]
#[template(path = "notes/search_fragment.html")]
struct SearchFragment {
    results: Results,
}

struct Results {
    query: String,
    user_id: String,
    hits: Vec<SearchHit>,
    error: Option<&'static str>,
}

impl Results {
    fn summary(&self) -> String {
        match (self.error, self.hits.len()) {
            (Some(error), _) => error.to_owned(),
            _ if self.query.trim().is_empty() => {
                "Type a few words to search your notes.".to_owned()
            }
            (None, 0) => format!("No notes found for “{}”.", self.query),
            (None, 1) => "1 note found.".to_owned(),
            (None, count) if count == LIMIT as usize => format!("The best {count} matches."),
            (None, count) => format!("{count} notes found."),
        }
    }
}

#[derive(Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    q: String,
}

pub async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    uri: Uri,
    headers: HeaderMap,
    query: Result<Query<SearchQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(SearchQuery { q: query }) = query?;
    let (status, hits, error) = match search(&state.db, &actor, &query, LIMIT).await {
        Ok(hits) => (StatusCode::OK, hits, None),
        Err(Error::Invalid(error)) => (StatusCode::UNPROCESSABLE_ENTITY, Vec::new(), Some(error)),
        Err(error) => return Err(error.into()),
    };
    let results = Results {
        query,
        user_id: actor.user.id.clone(),
        hits,
        error,
    };
    if htmx::is_request(&headers) {
        let page = render(&SearchFragment { results })?;
        let history = [(history_header(&headers), uri.to_string())];
        return Ok((status, history, page).into_response());
    }
    let mut shell = Shell::open(&state, &actor.user, "").await?;
    shell.search = results.query.clone();
    Ok((status, render(&SearchPage { shell, results })?).into_response())
}

/// One step back leads to the page where the search began, not through every pause in typing.
fn history_header(headers: &HeaderMap) -> &'static str {
    let current = headers
        .get("hx-current-url")
        .and_then(|url| Url::parse(url.to_str().ok()?).ok());
    match current {
        Some(url) if url.path() == "/search" => "hx-replace-url",
        _ => "hx-push-url",
    }
}

use askama::Template;
use axum::{
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use url::Url;

use super::{WebActor, htmx, render, shell::Shell};
use crate::{
    AppState,
    actor::Actor,
    config::Module,
    drawers::search::{self as drawer_search, DrawerSearchHit},
    error::AppError,
    notes::search::{self as note_search, SearchHit},
};

/// Of each module.
const LIMIT: u32 = 50;

#[derive(Template)]
#[template(path = "search.html")]
struct SearchPage {
    shell: Shell,
    results: Results,
}

/// What HTMX puts in the current page while the user types.
#[derive(Template)]
#[template(path = "search_fragment.html")]
struct SearchFragment {
    results: Results,
}

struct Results {
    query: String,
    user_id: String,
    hits: Hits,
    error: Option<String>,
}

#[derive(Default)]
struct Hits {
    items: Vec<DrawerSearchHit>,
    notes: Vec<SearchHit>,
}

impl Results {
    fn summary(&self) -> String {
        if let Some(error) = &self.error {
            return error.clone();
        }
        let counts = [self.hits.items.len(), self.hits.notes.len()];
        match counts.iter().sum::<usize>() {
            _ if self.query.trim().is_empty() => "Type a few words to search.".to_owned(),
            0 => format!("No matches found for “{}”.", self.query),
            1 => "1 match found.".to_owned(),
            // There may be others.
            count if counts.contains(&(LIMIT as usize)) => format!("The first {count} matches."),
            count => format!("{count} matches found."),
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
    let (status, hits, error) = match find(&state, &actor, &query).await {
        Ok(hits) => (StatusCode::OK, hits, None),
        Err(AppError::Refused(status, error)) => (status, Hits::default(), Some(error)),
        Err(error) => return Err(error),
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
        // Always 200: HTMX does not show the content of an error, such as why a query is refused.
        return Ok((StatusCode::OK, history, page).into_response());
    }
    let mut shell = Shell::open(&state, &actor.user, "").await?;
    shell.search = results.query.clone();
    Ok((status, render(&SearchPage { shell, results })?).into_response())
}

/// In the modules that are on. If one of them refuses the query, there are no results from the other.
async fn find(state: &AppState, actor: &Actor, query: &str) -> Result<Hits, AppError> {
    let modules = &state.config.modules;
    let mut hits = Hits::default();
    if modules.contains(&Module::Drawers) {
        hits.items = drawer_search::search(&state.db, actor, query, LIMIT).await?;
    }
    if modules.contains(&Module::Notes) {
        hits.notes = note_search::search(&state.db, actor, query, LIMIT).await?;
    }
    Ok(hits)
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

pub mod access;
pub mod account;
pub mod connect;
pub mod drawers;
pub mod family;
pub mod google;
pub mod htmx;
pub mod invite;
pub mod lists;
pub mod login;
pub mod notes;
pub mod setup;
mod shell;
mod time;

use askama::Template;
use axum::{
    extract::{FromRequestParts, Path, RawQuery, State},
    http::request::Parts,
    response::{Html, IntoResponse, Redirect, Response},
};
use serde::de::DeserializeOwned;
use url::form_urlencoded;

use crate::{
    AppState,
    actor::{Actor, ActorKind},
    auth::extract::CurrentUser,
    config::Module,
    drawers::model::Drawer,
    error::AppError,
    notes::service as note_service,
    repo::users::User,
    tasks::{lists as task_lists, model::ListKind},
};
use shell::Shell;

/// What the address of the list of notes can have. The list was at `/` before it moved to `/notes`.
const NOTE_FILTERS: [&str; 4] = ["folder", "tag", "shared", "cursor"];

/// A drawer for each kind of thing, with how many of them the user has there.
#[derive(Template)]
#[template(path = "dashboard.html")]
struct Dashboard {
    shell: Shell,
    notes: i64,
    todos: usize,
    checklists: usize,
    /// Those that the family made, with the number of items in each.
    drawers: Vec<(Drawer, i64)>,
}

pub async fn dashboard(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    RawQuery(query): RawQuery,
) -> Result<Response, AppError> {
    let shell = Shell::open(&state, &actor.user, "/").await?;
    if shell.has_notes
        && let Some(query) = query.filter(|query| filters_notes(query))
    {
        let notes = format!("{}?{query}", notes::links::NOTES);
        return Ok(Redirect::to(&notes).into_response());
    }
    let notes = match shell.has_notes {
        true => note_service::count(&state.db, &actor).await?,
        false => 0,
    };
    let lists = match shell.has_tasks {
        true => task_lists::list(&state.db, &actor, false).await?,
        false => Vec::new(),
    };
    let drawers = match state.config.modules.contains(&Module::Drawers) {
        true => drawers::on_dashboard(&state.db, &actor).await?,
        false => Vec::new(),
    };
    // Their pages show the done ones apart, so they do not count.
    let active = |kind| {
        let of_kind = lists.iter().filter(|list| list.kind == kind);
        of_kind.filter(|list| !list.is_done()).count()
    };
    render(&Dashboard {
        shell,
        notes,
        todos: active(ListKind::Todo),
        checklists: active(ListKind::Checklist),
        drawers,
    })
}

fn filters_notes(query: &str) -> bool {
    form_urlencoded::parse(query.as_bytes()).any(|(name, _)| NOTE_FILTERS.contains(&&*name))
}

/// The signed-in user, as the services know him.
pub struct WebActor(Actor);

impl FromRequestParts<AppState> for WebActor {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let CurrentUser(user) = CurrentUser::from_request_parts(parts, state).await?;
        Ok(Self(actor(user)))
    }
}

fn actor(user: User) -> Actor {
    Actor {
        kind: ActorKind::User,
        label: user.name.clone(),
        user,
    }
}

/// The variable parts of the path; an address that cannot be read does not exist.
pub struct Segments<T>(T);

impl<T: DeserializeOwned + Send> FromRequestParts<AppState> for Segments<T> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        match Path::from_request_parts(parts, state).await {
            Ok(Path(segments)) => Ok(Self(segments)),
            Err(_) => Err(AppError::NotFound),
        }
    }
}

pub(crate) fn render(template: &impl Template) -> Result<Response, AppError> {
    Ok(Html(template.render()?).into_response())
}

/// The value of `Content-Disposition` for a file to download. Has the name twice: in plain ASCII, and exactly, encoded as in RFC 5987.
fn attachment(file_name: &str) -> String {
    let is_plain = |character: char| {
        character.is_ascii_alphanumeric() || matches!(character, ' ' | '-' | '.' | '_' | '(' | ')')
    };
    let plain = file_name.replace(|character| !is_plain(character), "_");
    let encoded = file_name.bytes().map(|byte| match byte {
        b'-' | b'.' | b'_' => char::from(byte).to_string(),
        _ if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
        _ => format!("%{byte:02X}"),
    });
    let encoded: String = encoded.collect();
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_names_stay_inside_the_header_value() {
        assert_eq!(
            attachment("a\"; x=\r\n%é.md"),
            "attachment; filename=\"a__ x_____.md\"; \
             filename*=UTF-8''a%22%3B%20x%3D%0D%0A%25%C3%A9.md"
        );
    }
}

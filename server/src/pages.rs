pub mod google;
pub mod htmx;
pub mod invite;
pub mod login;
pub mod notes;
pub mod setup;
mod shell;
mod time;

use askama::Template;
use axum::response::{Html, IntoResponse, Response};

use crate::{auth::extract::CurrentUser, error::AppError};
use shell::Shell;

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    shell: Shell,
}

/// The first page when no module brings its own.
pub async fn home(CurrentUser(user): CurrentUser) -> Result<Response, AppError> {
    render(&Home {
        shell: Shell::without_notes(&user),
    })
}

pub(crate) fn render(template: &impl Template) -> Result<Response, AppError> {
    Ok(Html(template.render()?).into_response())
}

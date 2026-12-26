pub mod google;
pub mod invite;
pub mod login;
pub mod setup;

use askama::Template;
use axum::response::{Html, IntoResponse, Response};

use crate::{auth::extract::CurrentUser, error::AppError};

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    user_name: String,
}

pub async fn home(CurrentUser(user): CurrentUser) -> Result<Response, AppError> {
    render(&Home {
        user_name: user.name,
    })
}

pub(crate) fn render(template: &impl Template) -> Result<Response, AppError> {
    Ok(Html(template.render()?).into_response())
}

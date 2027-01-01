use askama::Template;
use axum::{
    extract::{
        Form, Path, State,
        rejection::{FormRejection, PathRejection},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use super::render;
use crate::{
    AppState,
    auth::{
        invite::{self, Acceptance},
        session,
    },
    error::AppError,
    secret::Secret,
};

#[derive(Template)]
#[template(path = "auth/invite.html")]
struct InvitePage<'a> {
    email: &'a str,
    name: &'a str,
    error: Option<&'a str>,
    google_url: Option<String>,
}

#[derive(Template)]
#[template(path = "auth/invite_invalid.html")]
struct InvalidInvitePage;

#[derive(Deserialize)]
pub struct InviteForm {
    name: String,
    password: Secret,
}

type TokenPath = Result<Path<Secret>, PathRejection>;

pub async fn show(State(state): State<AppState>, token: TokenPath) -> Result<Response, AppError> {
    let Ok(Path(token)) = token else {
        return invalid();
    };
    let Some(invite) = invite::find_valid(&state.db, token.expose()).await? else {
        return invalid();
    };
    render(&InvitePage {
        email: &invite.email,
        name: "",
        error: None,
        google_url: google_url(&state, &token),
    })
}

pub async fn submit(
    State(state): State<AppState>,
    token: TokenPath,
    headers: HeaderMap,
    form: Result<Form<InviteForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Ok(Path(token)) = token else {
        return invalid();
    };
    // A bad invitation gets the same page even with a form that cannot be read.
    if form.is_err()
        && invite::find_valid(&state.db, token.expose())
            .await?
            .is_none()
    {
        return invalid();
    }
    let Form(InviteForm { name, password }) = form?;
    let session = session::token_from_cookie(&state.config, &headers);
    match invite::accept_with_password(&state.db, token.expose(), &name, &password, session).await?
    {
        Acceptance::SignedIn(token) => {
            let cookie = session::cookie(&state.config, &token);
            Ok((cookie, Redirect::to("/")).into_response())
        }
        Acceptance::Rejected { email, error } => {
            let page = render(&InvitePage {
                email: &email,
                name: &name,
                error: Some(error),
                google_url: google_url(&state, &token),
            })?;
            Ok((StatusCode::UNPROCESSABLE_ENTITY, page).into_response())
        }
        Acceptance::InvalidInvite => invalid(),
    }
}

/// The same page whatever is wrong with the invitation.
pub(super) fn invalid() -> Result<Response, AppError> {
    Ok((StatusCode::NOT_FOUND, render(&InvalidInvitePage)?).into_response())
}

/// `token` belongs to a valid invitation, so it has only characters that are safe in a URL.
fn google_url(state: &AppState, token: &Secret) -> Option<String> {
    let enabled = state.config.google.is_some();
    enabled.then(|| format!("/auth/google?invite={}", token.expose()))
}

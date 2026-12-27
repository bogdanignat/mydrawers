//! The page where the user decides. It is shown every time: anyone can use the name of a known app.

use askama::Template;
use axum::{
    extract::{
        Form, Query, State,
        rejection::{FormRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use url::Url;

use super::{
    authorize::{Authorization, Parameters, Refusal, validate},
    grants::{self, Approval},
    redirect_uri,
};
use crate::{
    AppState,
    auth::{extract::CurrentUser, next::login_url, scopes::Scopes, session},
    error::AppError,
    pages::{
        access::{self, Field},
        render,
    },
    repo::{oauth_clients::ClientKind, users::User},
    security::FormTarget,
};

#[derive(Template)]
#[template(path = "oauth/consent.html")]
struct ConsentPage<'a> {
    user: &'a User,
    app_name: &'a str,
    /// The site that describes the app; only its owner can use it.
    app_host: Option<String>,
    redirect_host: &'a str,
    /// Any program on the user's computer can receive the code.
    local_only: bool,
    access: Vec<Field>,
    error: Option<&'a str>,
}

#[derive(Template)]
#[template(path = "oauth/refused.html")]
struct RefusedPage {
    reason: &'static str,
}

#[derive(Deserialize)]
pub struct Decision {
    /// Who was signed in when the page was shown.
    user_id: String,
    #[serde(flatten)]
    access: Scopes,
    decision: Answer,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Answer {
    Allow,
    Deny,
}

type AuthorizeQuery = Result<Query<Parameters>, QueryRejection>;

pub async fn show(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    query: AuthorizeQuery,
) -> Result<Response, AppError> {
    match read(&state, query).await {
        Ok(authorization) => page(&user, &authorization, &authorization.preselected, None),
        Err(refusal) => refuse(refusal),
    }
}

/// The form has no action, so the request comes again in the query and is checked again.
pub async fn submit(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    headers: HeaderMap,
    query: AuthorizeQuery,
    form: Result<Form<Decision>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(form) = form?;
    let authorization = match read(&state, query).await {
        Ok(authorization) => authorization,
        Err(refusal) => return refuse(refusal),
    };
    if form.user_id != user.id {
        let error = "You are now signed in with another account. Check it and decide again.";
        let error = Some((StatusCode::CONFLICT, error));
        return page(&user, &authorization, &authorization.preselected, error);
    }
    let issuer = &state.config.public_url;
    if let Answer::Deny = form.decision {
        let answer = authorization.answer(issuer, "error", "access_denied");
        return Ok(Redirect::to(&answer).into_response());
    }
    let scopes = form.access;
    // The page offers only what the app asked for.
    if !scopes.is_within(&authorization.wanted) {
        return Err(AppError::BadRequest(StatusCode::UNPROCESSABLE_ENTITY));
    }
    if scopes.is_empty() {
        let error = "You have not allowed any access. Choose some, or deny the request.";
        let error = Some((StatusCode::UNPROCESSABLE_ENTITY, error));
        return page(&user, &authorization, &scopes, error);
    }
    let session = session::token_from_cookie(&state.config, &headers);
    match grants::approve(&state.db, &user.id, session, &authorization, &scopes).await? {
        Approval::Granted(code) => {
            let answer = authorization.answer(issuer, "code", code.expose());
            Ok(Redirect::to(&answer).into_response())
        }
        Approval::SignedOut => Err(AppError::SignIn(login_url("/"))),
        Approval::ClientChanged => refuse(Refusal::Because(
            "This app is no longer registered. Please connect it again.",
        )),
    }
}

async fn read(state: &AppState, query: AuthorizeQuery) -> Result<Authorization, Refusal> {
    let unreadable = "The request of this app could not be read.";
    let Query(parameters) = query.map_err(|_| Refusal::Because(unreadable))?;
    validate(state, parameters).await
}

fn page(
    user: &User,
    authorization: &Authorization,
    chosen: &Scopes,
    error: Option<(StatusCode, &str)>,
) -> Result<Response, AppError> {
    let Authorization {
        client, redirect, ..
    } = authorization;
    let app_url = match client.kind {
        ClientKind::Cimd => Url::parse(&client.client_id).ok(),
        ClientKind::Dcr => None,
    };
    let page = render(&ConsentPage {
        user,
        app_name: &client.name,
        app_host: app_url.and_then(|url| url.host_str().map(str::to_owned)),
        redirect_host: redirect.host_str().unwrap_or_default(),
        local_only: client
            .redirect_uris
            .0
            .iter()
            .all(|uri| redirect_uri::is_local(uri)),
        access: access::fields(&authorization.wanted, chosen),
        error: error.map(|(_, message)| message),
    })?;
    let status = error.map_or(StatusCode::OK, |(status, _)| status);
    let mut response = (status, page).into_response();
    let target = FormTarget(redirect.origin().ascii_serialization());
    response.extensions_mut().insert(target);
    Ok(response)
}

fn refuse(refusal: Refusal) -> Result<Response, AppError> {
    match refusal {
        Refusal::Because(reason) => {
            let page = render(&RefusedPage { reason })?;
            Ok((StatusCode::BAD_REQUEST, page).into_response())
        }
        Refusal::Internal(error) => Err(error.into()),
    }
}

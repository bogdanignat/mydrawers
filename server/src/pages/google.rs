use std::sync::Arc;

use axum::{
    Extension,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use super::{invite, login};
use crate::{
    AppState,
    auth::{
        client_ip::ClientIp,
        cookie, csrf,
        google::{
            account::{self, Outcome},
            flow::{self, Purpose},
            provider::Provider,
        },
        invite::find_valid,
        next::safe_next,
        rate_limit::{self, Reservation},
        session,
    },
    error::AppError,
    secret::Secret,
};

#[derive(Deserialize)]
pub struct StartQuery {
    #[serde(default)]
    next: String,
    invite: Option<Secret>,
    /// `1` adds Google to the account that is signed in.
    link: Option<u8>,
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    state: Secret,
    code: Option<Secret>,
    error: Option<String>,
}

/// A link, not a form: the CSP would block the redirect that follows a form.
pub async fn start(
    State(state): State<AppState>,
    Extension(provider): Extension<Arc<Provider>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    query: Result<Query<StartQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) = query?;
    let next = safe_next(&query.next).unwrap_or("/");
    let link_user_id = match query.link {
        Some(1) => Some(user_who_links(&state, &headers).await?),
        _ => None,
    };
    let reservation = rate_limit::reserve_google_start(&state.db, &ip).await?;
    if let Reservation::Limited { retry_after } = reservation {
        return login::limited(&state.config, "", next, retry_after);
    }
    let invite_id = match query.invite {
        Some(token) => match find_valid(&state.db, token.expose()).await? {
            Some(invite) => Some(invite.id),
            None => return invite::invalid(),
        },
        None => None,
    };

    let purpose = Purpose {
        redirect_to: next,
        invite_id,
        link_user_id,
    };
    let browser = cookie::get(&state.config, &headers, flow::COOKIE);
    match flow::start(&state.db, &state.config, &provider, browser, purpose).await {
        Ok((url, cookie)) => Ok(([cookie], Redirect::to(&url)).into_response()),
        Err(error) => {
            tracing::error!("cannot start the Google sign-in: {error:#}");
            let message = "Google sign-in is not available right now. Please try again later.";
            let status = StatusCode::SERVICE_UNAVAILABLE;
            login::page(&state.config, status, "", next, Some(message))
        }
    }
}

/// Another site must not be able to start this: with its own account signed in at Google, it would
/// get into the user's account here.
async fn user_who_links(state: &AppState, headers: &HeaderMap) -> Result<String, AppError> {
    if !csrf::is_same_origin(headers, &state.config.public_url) {
        return Err(AppError::Forbidden);
    }
    let user = match session::token_from_cookie(&state.config, headers) {
        Some(token) => session::find_user(&state.db, token).await?,
        None => None,
    };
    match user {
        Some(user) => Ok(user.id),
        None => Err(AppError::SignIn("/login".to_owned())),
    }
}

pub async fn callback(
    State(state): State<AppState>,
    Extension(provider): Extension<Arc<Provider>>,
    headers: HeaderMap,
    query: Result<Query<CallbackQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) = query?;
    let refuse = |next: &str, error| {
        login::page(&state.config, StatusCode::FORBIDDEN, "", next, Some(error))
    };

    let browser = cookie::get(&state.config, &headers, flow::COOKIE);
    let Some(started) = flow::take(&state.db, &query.state, browser).await? else {
        return refuse("/", "This sign-in has expired. Please try again.");
    };
    let next = &started.redirect_to;
    let (Some(code), None) = (query.code, query.error) else {
        return refuse(next, "Google sign-in was cancelled.");
    };
    let google = match provider.identify(&code, &started).await {
        Ok(google) => google,
        Err(error) => {
            tracing::warn!("Google sign-in failed: {error:#}");
            return refuse(next, "Google sign-in failed. Please try again.");
        }
    };

    let session = session::token_from_cookie(&state.config, &headers);
    match account::enter(&state.db, &started, &google, session).await? {
        Outcome::SignedIn(token) => {
            let cookie = session::cookie(&state.config, &token);
            Ok((cookie, Redirect::to(next)).into_response())
        }
        Outcome::Linked => Ok(Redirect::to(next).into_response()),
        Outcome::Refused => refuse(
            next,
            "This Google account cannot sign in here. Use your password or ask for an invitation.",
        ),
        Outcome::NotInvitedEmail => refuse(
            next,
            "Choose the Google account of the invited email address.",
        ),
        Outcome::LinkRefused => refuse(next, "This Google account could not be linked."),
    }
}

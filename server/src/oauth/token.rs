//! The endpoints where clients exchange and give up their tokens.

use axum::{
    Json,
    extract::{Form, State, rejection::FormRejection},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    authorize::non_empty,
    error::{INVALID_REQUEST, OauthError},
    exchange::{self, ACCESS_LIFETIME},
};
use crate::{
    AppState,
    repo::oauth_grants,
    secret::{Secret, token_hash},
};

#[derive(Deserialize)]
pub struct TokenForm {
    #[serde(default, deserialize_with = "non_empty")]
    grant_type: Option<String>,
    #[serde(default, deserialize_with = "non_empty")]
    client_id: Option<String>,
    #[serde(default, deserialize_with = "non_empty")]
    resource: Option<String>,
    code: Option<Secret>,
    code_verifier: Option<Secret>,
    #[serde(default, deserialize_with = "non_empty")]
    redirect_uri: Option<String>,
    refresh_token: Option<Secret>,
    #[serde(default, deserialize_with = "non_empty")]
    scope: Option<String>,
}

pub async fn exchange(
    State(state): State<AppState>,
    form: Result<Form<TokenForm>, FormRejection>,
) -> Result<Json<Value>, OauthError> {
    let Form(form) = form.map_err(|_| INVALID_REQUEST)?;
    if form
        .resource
        .is_some_and(|resource| resource != state.config.mcp_url())
    {
        return Err(OauthError::Refused("invalid_target"));
    }
    let client_id = form.client_id.as_deref();
    let tokens = match form.grant_type.as_deref() {
        Some("authorization_code") => {
            let (Some(code), Some(verifier)) = (form.code, form.code_verifier) else {
                return Err(INVALID_REQUEST);
            };
            let redirect_uri = form.redirect_uri.as_deref();
            exchange::redeem_code(&state.db, &code, &verifier, client_id, redirect_uri).await?
        }
        Some("refresh_token") => {
            let token = form.refresh_token.ok_or(INVALID_REQUEST)?;
            exchange::refresh(&state.db, &token, client_id, form.scope.as_deref()).await?
        }
        Some(_) => return Err(OauthError::Refused("unsupported_grant_type")),
        None => return Err(INVALID_REQUEST),
    };
    Ok(Json(json!({
        "access_token": tokens.access.expose(),
        "token_type": "Bearer",
        "expires_in": ACCESS_LIFETIME,
        "refresh_token": tokens.refresh.expose(),
        "scope": tokens.scopes.to_string(),
    })))
}

#[derive(Deserialize)]
pub struct RevokeForm {
    token: Secret,
    #[serde(default, deserialize_with = "non_empty")]
    client_id: Option<String>,
}

/// Any token of a grant ends the whole grant. The answer does not say if there was one (RFC 7009).
pub async fn revoke(
    State(state): State<AppState>,
    form: Result<Form<RevokeForm>, FormRejection>,
) -> Result<StatusCode, OauthError> {
    let Form(form) = form.map_err(|_| INVALID_REQUEST)?;
    let hash = token_hash(form.token.expose());
    oauth_grants::revoke_by_token(&state.db, hash, form.client_id.as_deref()).await?;
    Ok(StatusCode::OK)
}

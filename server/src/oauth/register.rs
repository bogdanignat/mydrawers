//! Dynamic Client Registration (RFC 7591). Anyone can call it, so what it stores is limited.

use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::{StatusCode, header::RETRY_AFTER},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use super::{
    client::{UNUSED_LIFETIME, clean_name},
    error::OauthError,
    redirect_uri,
};
use crate::{
    AppState,
    auth::{
        client_ip::ClientIp,
        rate_limit::{self, Reservation},
    },
    db::{self, now},
    repo::oauth_clients::{self, Client, ClientKind, RedirectUris},
};

const MAX_REDIRECT_URIS: usize = 5;
/// Clients that nobody has approved yet.
const MAX_UNUSED: i64 = 1000;

/// The rest of what clients send does not matter here.
#[derive(Deserialize)]
pub struct Registration {
    client_name: Option<String>,
    #[serde(default)]
    redirect_uris: Vec<String>,
}

pub async fn register(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    body: Result<Json<Registration>, JsonRejection>,
) -> Result<Response, OauthError> {
    if let Reservation::Limited { retry_after } =
        rate_limit::reserve_registration(&state.db, &ip).await?
    {
        let headers = [(RETRY_AFTER, retry_after.to_string())];
        return Ok((StatusCode::TOO_MANY_REQUESTS, headers).into_response());
    }
    let Json(registration) = body.map_err(|_| OauthError::Refused("invalid_client_metadata"))?;
    let redirect_uris = registration.redirect_uris;
    let valid = (1..=MAX_REDIRECT_URIS).contains(&redirect_uris.len())
        && redirect_uris
            .iter()
            .all(|uri| redirect_uri::parse(uri).is_some());
    if !valid {
        return Err(OauthError::Refused("invalid_redirect_uri"));
    }

    let client = Client {
        client_id: Uuid::now_v7().to_string(),
        kind: ClientKind::Dcr,
        name: clean_name(registration.client_name.as_deref()),
        redirect_uris: RedirectUris(redirect_uris),
        fetched_at: None,
    };
    let mut tx = db::begin_write(&state.db).await?;
    oauth_clients::delete_unused(&mut *tx, now() - UNUSED_LIFETIME).await?;
    oauth_clients::trim_unused(&mut *tx, ClientKind::Dcr, MAX_UNUSED - 1).await?;
    oauth_clients::save(&mut *tx, &client).await?;
    tx.commit().await?;

    // What the client got, which can be different from what it asked for.
    let registered = json!({
        "client_id": client.client_id,
        "client_id_issued_at": now(),
        "client_name": client.name,
        "redirect_uris": client.redirect_uris.0,
        "token_endpoint_auth_method": "none",
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
    });
    Ok((StatusCode::CREATED, Json(registered)).into_response())
}

//! How a client that knows only the address of `/mcp` finds everything else.

use axum::{Json, extract::State};
use serde_json::{Value, json};

use crate::{
    AppState,
    auth::scopes::{Access, Scopes},
};

/// RFC 9728.
pub async fn resource(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "resource": state.config.mcp_url(),
        "authorization_servers": [state.config.public_url],
        "scopes_supported": Scopes::to(&state.config.modules, Access::Write).names(),
        "bearer_methods_supported": ["header"],
    }))
}

/// RFC 8414.
pub async fn server(State(state): State<AppState>) -> Json<Value> {
    let issuer = &state.config.public_url;
    // Every client gets a refresh token; some look for this scope before they expect one.
    let mut scopes = Scopes::to(&state.config.modules, Access::Write).names();
    scopes.push("offline_access".to_owned());
    let mut metadata = json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/oauth/authorize"),
        "token_endpoint": format!("{issuer}/oauth/token"),
        "revocation_endpoint": format!("{issuer}/oauth/revoke"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
        "scopes_supported": scopes,
    });
    if state.config.oauth_dcr {
        metadata["registration_endpoint"] = format!("{issuer}/oauth/register").into();
    }
    Json(metadata)
}

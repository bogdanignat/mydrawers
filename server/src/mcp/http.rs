//! Stateless Streamable HTTP on `/mcp`: every request carries its token, and nothing is kept
//! between requests.

use std::sync::Arc;

use axum::{
    Router,
    extract::{Request, State},
    http::{HeaderValue, header::HOST, uri::Authority},
    middleware,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use url::Url;

use super::{caller::CallerSource, server::Server};
use crate::{AppState, auth::bearer, security};

const BODY_LIMIT: usize = 1024 * 1024;
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

pub fn routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route_service("/mcp", service(state))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            bearer::require,
        ))
        .route_layer(middleware::map_request_with_state(
            state.clone(),
            add_default_port,
        ))
        .route_layer(middleware::map_response(security::forbid_storing))
}

/// Answers only requests that went through `bearer::require`.
fn service(state: &AppState) -> StreamableHttpService<Server, NeverSessionManager> {
    let public_url = Url::parse(&state.config.public_url).expect("checked by Config");
    let hosts = allowed_hosts(&public_url);
    let origins = hosts
        .iter()
        .map(|host| format!("{}://{host}", public_url.scheme()));
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_max_request_body_bytes(BODY_LIMIT)
        .with_allowed_origins(origins)
        .with_allowed_hosts(hosts);
    let server = Server::new(state.db.clone(), CallerSource::HttpRequest);
    StreamableHttpService::new(move || Ok(server.clone()), Arc::default(), config)
}

/// Always with a port: rmcp lets an entry without one match any port.
fn allowed_hosts(public_url: &Url) -> Vec<String> {
    let host = public_url.host_str().expect("checked by Config");
    let port = public_url.port_or_known_default();
    let port = port.expect("known for http and https");
    let names = match LOOPBACK.contains(&host) {
        true => LOOPBACK.to_vec(),
        false => vec![host],
    };
    let hosts = names.iter().map(|name| format!("{name}:{port}"));
    hosts.collect()
}

/// Clients leave the default port out of `Host`, but rmcp compares it with `allowed_hosts` as it is.
async fn add_default_port(State(state): State<AppState>, mut request: Request) -> Request {
    let port = if state.config.is_https() { 443 } else { 80 };
    let host = request.headers().get(HOST);
    let host = host.and_then(|host| Authority::try_from(host.as_bytes()).ok());
    if let Some(host) = host.filter(|host| host == host.host())
        && let Ok(host) = HeaderValue::try_from(format!("{host}:{port}"))
    {
        request.headers_mut().insert(HOST, host);
    }
    request
}

#[cfg(test)]
mod tests {
    use std::env::VarError;

    use axum::{
        body::{Body, to_bytes},
        http::header::{ACCEPT, CONTENT_TYPE},
    };
    use tower::ServiceExt;

    use super::*;
    use crate::{config::Config, db};

    #[tokio::test]
    async fn request_without_an_identity_is_an_internal_error() {
        let directory = tempfile::tempdir().unwrap();
        let state = AppState {
            config: Arc::new(Config::from_env(|_| Err(VarError::NotPresent)).unwrap()),
            db: db::open(&directory.path().join("test.db")).await.unwrap(),
        };
        let request = Request::post("/mcp")
            .header(HOST, "localhost:8080")
            .header(ACCEPT, "application/json, text/event-stream")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"notes_list"}}"#,
            ))
            .unwrap();

        let response = service(&state).oneshot(request).await.unwrap();
        let body = to_bytes(Body::new(response.into_body()), usize::MAX).await;
        let body = String::from_utf8(body.unwrap().to_vec()).unwrap();
        assert!(body.contains("-32603"), "{body}");
        assert!(!body.contains("identity"), "{body}");
    }
}

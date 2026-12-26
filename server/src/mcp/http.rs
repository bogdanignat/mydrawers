//! Stateless Streamable HTTP on `/mcp`: every request carries its token, and nothing is kept
//! between requests.

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{
        HeaderValue, StatusCode,
        header::{AUTHORIZATION, HOST, ORIGIN},
        uri::Authority,
    },
    middleware,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use tokio::time::timeout;
use url::Url;

use super::{caller::CallerSource, server::Server};
use crate::{AppState, auth::bearer, error::AppError, security};

const BODY_LIMIT: usize = 1024 * 1024;
const BODY_TIMEOUT: Duration = Duration::from_secs(30);
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

pub fn routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route_service("/mcp", service(state))
        // The last one added runs first.
        .route_layer(middleware::map_request(read_body))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            bearer::require,
        ))
        .route_layer(middleware::map_request_with_state(
            state.clone(),
            add_default_port,
        ))
        .route_layer(middleware::map_request(refuse_duplicate_headers))
        .route_layer(middleware::map_response(security::forbid_storing))
}

fn service(state: &AppState) -> StreamableHttpService<Server, NeverSessionManager> {
    let public_url = Url::parse(&state.config.public_url).expect("checked by Config");
    let hosts = allowed_hosts(&public_url);
    let origins = hosts
        .iter()
        .map(|host| format!("{}://{host}", public_url.scheme()));
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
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

/// Software in front of the server may have looked at the other value.
async fn refuse_duplicate_headers(request: Request) -> Result<Request, AppError> {
    let duplicate = |name| request.headers().get_all(name).iter().nth(1).is_some();
    if [HOST, ORIGIN, AUTHORIZATION].into_iter().any(duplicate) {
        return Err(AppError::BadRequest(StatusCode::BAD_REQUEST));
    }
    Ok(request)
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

/// rmcp would wait for the body without a time limit.
async fn read_body(request: Request) -> Result<Request, AppError> {
    let (parts, body) = request.into_parts();
    let body = timeout(BODY_TIMEOUT, to_bytes(body, BODY_LIMIT))
        .await
        .map_err(|_| AppError::BadRequest(StatusCode::REQUEST_TIMEOUT))?
        // Too large, or the client is gone and does not see the answer.
        .map_err(|_| AppError::BadRequest(StatusCode::PAYLOAD_TOO_LARGE))?;
    Ok(Request::from_parts(parts, Body::from(body)))
}

#[cfg(test)]
mod tests {
    use std::env::VarError;

    use axum::http::header::{ACCEPT, CONTENT_TYPE};
    use tower::ServiceExt;

    use super::*;
    use crate::{config::Config, db, oauth::fetch};

    #[tokio::test]
    async fn tools_need_a_token_even_without_the_middleware() {
        let directory = tempfile::tempdir().unwrap();
        let state = AppState {
            config: Arc::new(Config::from_env(|_| Err(VarError::NotPresent)).unwrap()),
            db: db::open(&directory.path().join("test.db")).await.unwrap(),
            fetch_document: fetch::from_internet(),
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
        assert!(body.contains("-32600"), "{body}");
        assert!(!body.contains("result"), "{body}");
    }
}

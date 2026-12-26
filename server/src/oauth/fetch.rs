//! Reads a document from an address that a stranger has chosen. It must never reach the server's own
//! network.

use std::{net::SocketAddr, pin::Pin, sync::Arc, time::Duration};

use axum::http::{StatusCode, header::ACCEPT};
use openidconnect::reqwest::{Client, redirect::Policy};
use tokio::{net::lookup_host, time::timeout};
use url::Url;

use super::address::is_public;

/// For everything, from the name lookup to the last byte.
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_SIZE: usize = 10 * 1024;
const USER_AGENT: &str = concat!("mydrawers/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    /// It may work later.
    Unavailable,
    /// The address, or what it answers, is not acceptable.
    Refused,
}

type Fetched = Result<Vec<u8>, FetchError>;
/// A value, so that tests can answer without the internet.
pub type Fetch = Arc<dyn Fn(Url) -> Pin<Box<dyn Future<Output = Fetched> + Send>> + Send + Sync>;

/// The URL must already be checked with `document::url`.
pub fn from_internet() -> Fetch {
    Arc::new(|url| {
        Box::pin(async move {
            let fetched = timeout(TIMEOUT, fetch(url)).await;
            fetched.unwrap_or(Err(FetchError::Unavailable))
        })
    })
}

async fn fetch(url: Url) -> Fetched {
    let host = url.host_str().ok_or(FetchError::Refused)?;
    let found = lookup_host((host, 443)).await;
    let addresses: Vec<_> = found.map_err(|_| FetchError::Unavailable)?.collect();
    if addresses.is_empty() {
        return Err(FetchError::Unavailable);
    }
    if !addresses.iter().all(|address| is_public(address.ip())) {
        return Err(FetchError::Refused);
    }
    get(url, &addresses).await
}

/// Connects only to `addresses`: a second lookup could give others than the checked ones.
async fn get(url: Url, addresses: &[SocketAddr]) -> Fetched {
    let unavailable = |_| FetchError::Unavailable;
    let host = url.host_str().ok_or(FetchError::Refused)?;
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .resolve_to_addrs(host, addresses)
        .user_agent(USER_AGENT)
        .build()
        .map_err(unavailable)?;
    let request = client.get(url).header(ACCEPT, "application/json");
    let mut response = request.send().await.map_err(unavailable)?;
    match response.status() {
        StatusCode::OK => {}
        status if status.is_server_error() => return Err(FetchError::Unavailable),
        _ => return Err(FetchError::Refused),
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(unavailable)? {
        if body.len() + chunk.len() > MAX_SIZE {
            return Err(FetchError::Refused);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use axum::{Router, response::Redirect, routing};
    use tokio::net::TcpListener;

    use super::*;

    /// Reads from a local server under a name that no DNS knows.
    async fn get_local(path: &str) -> Fetched {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let routes = Router::new()
            .route("/full", routing::get("x".repeat(MAX_SIZE)))
            .route("/large", routing::get("x".repeat(MAX_SIZE + 1)))
            .route("/redirect", routing::get(Redirect::temporary("/full")))
            .route("/broken", routing::get(StatusCode::BAD_GATEWAY));
        tokio::spawn(async { axum::serve(listener, routes).await });
        let url = format!("http://pinned.invalid:{}{path}", address.port());
        get(url.parse().unwrap(), &[address]).await
    }

    #[tokio::test]
    async fn reads_only_small_documents_without_redirects() {
        assert_eq!(get_local("/full").await.unwrap().len(), MAX_SIZE);
        for refused in ["/large", "/redirect", "/missing"] {
            let error = get_local(refused).await.unwrap_err();
            assert_eq!(error, FetchError::Refused, "{refused}");
        }
        let error = get_local("/broken").await.unwrap_err();
        assert_eq!(error, FetchError::Unavailable);
    }

    #[tokio::test]
    async fn names_of_the_own_network_are_refused() {
        let fetch = from_internet();
        for url in ["https://localhost/client", "https://127.0.0.1/client"] {
            let error = fetch(url.parse().unwrap()).await.unwrap_err();
            assert_eq!(error, FetchError::Refused, "{url}");
        }
    }
}

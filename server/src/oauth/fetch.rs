//! Reads a document from an address that a stranger has chosen.

use std::{net::SocketAddr, pin::Pin, sync::Arc, time::Duration};

use axum::http::{StatusCode, header::ACCEPT};
use url::Url;

use crate::outbound::{self, Failure};

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_SIZE: usize = 10 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    /// It may work later.
    Unavailable,
    /// The address, or what it answers, is not acceptable.
    Refused,
}

impl From<Failure> for FetchError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Unreachable | Failure::Timeout => Self::Unavailable,
            Failure::NotPublic | Failure::AnswerTooLong => Self::Refused,
        }
    }
}

type Fetched = Result<Vec<u8>, FetchError>;
/// A value, so that tests can answer without the internet.
pub type Fetch = Arc<dyn Fn(Url) -> Pin<Box<dyn Future<Output = Fetched> + Send>> + Send + Sync>;

/// The URL must already be checked with `document::url`.
pub fn from_internet() -> Fetch {
    Arc::new(|url| {
        Box::pin(async move {
            let fetched = outbound::within(TIMEOUT, async { Ok(fetch(url).await) }).await;
            fetched?
        })
    })
}

async fn fetch(url: Url) -> Fetched {
    let addresses = outbound::resolve(&url).await?;
    get(url, &addresses).await
}

async fn get(url: Url, addresses: &[SocketAddr]) -> Fetched {
    let client = outbound::client(&url, addresses)?;
    let request = client.get(url).header(ACCEPT, "application/json");
    let response = request.send().await;
    let response = response.map_err(|_| FetchError::Unavailable)?;
    match response.status() {
        StatusCode::OK => {}
        status if status.is_server_error() => return Err(FetchError::Unavailable),
        _ => return Err(FetchError::Refused),
    }
    Ok(outbound::read(response, MAX_SIZE).await?)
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
        for url in [
            "https://localhost/client",
            "https://127.0.0.1/client",
            "https://[::1]/client",
            "https://example.com./client",
        ] {
            let error = fetch(url.parse().unwrap()).await.unwrap_err();
            assert_eq!(error, FetchError::Refused, "{url}");
        }
    }
}

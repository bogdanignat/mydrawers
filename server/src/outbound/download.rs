//! Downloads a file that the user has attached in a chat with ChatGPT, from the temporary link that
//! ChatGPT gives. The link gives access to the file, so it never goes to the log.

use std::{net::SocketAddr, pin::Pin, sync::Arc, time::Duration};

use axum::{body::Bytes, http::StatusCode};
use url::Url;

use super::{Failure, client, read, resolve, within};

/// Only from here and from its subdomains. With any other host, a hostile text in a note could make the
/// model put private data in an address, and this server would send it there.
const HOST: &str = "oaiusercontent.com";
const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_SIZE: usize = 25 * 1024 * 1024;
/// Of a name in DNS. Longer ones are cut in the log.
const MAX_HOST: usize = 253;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadError {
    /// It may work later.
    Unavailable,
    /// The link does not lead to a file, or no longer does.
    Refused,
    TooLarge,
}

impl From<Failure> for DownloadError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Unreachable | Failure::Timeout => Self::Unavailable,
            Failure::NotPublic => Self::Refused,
            Failure::AnswerTooLong => Self::TooLarge,
        }
    }
}

type Downloaded = Result<Bytes, DownloadError>;
/// A value, so that tests can answer without the internet.
pub type Download =
    Arc<dyn Fn(Url) -> Pin<Box<dyn Future<Output = Downloaded> + Send>> + Send + Sync>;

/// The address, only if it is one of OpenAI. If they start to use another host, the log has its name.
pub fn accepted(link: &str) -> Option<Url> {
    let url = Url::parse(link).ok()?;
    let host = url.host_str()?;
    let before = host.strip_suffix(HOST);
    if !before.is_some_and(|before| before.is_empty() || before.ends_with('.')) {
        let host = host.get(..MAX_HOST).unwrap_or(host);
        tracing::warn!(host, "refused to download a file from an unknown host");
        return None;
    }
    let is_plain = url.scheme() == "https"
        // `None` also for 443.
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none();
    is_plain.then_some(url)
}

/// The URL must come from `accepted`.
pub fn from_internet() -> Download {
    Arc::new(|url| {
        Box::pin(async {
            let downloaded = in_time(async move {
                let addresses = resolve(&url).await?;
                get(url, &addresses).await
            });
            // Without the address: the kind of the error is enough to know where to look.
            downloaded.await.inspect_err(|error| {
                tracing::warn!(?error, "could not download a file attached in a chat");
            })
        })
    })
}

async fn in_time(download: impl Future<Output = Downloaded>) -> Downloaded {
    within(TIMEOUT, async { Ok(download.await) }).await?
}

async fn get(url: Url, addresses: &[SocketAddr]) -> Downloaded {
    let response = client(&url, addresses)?.get(url).send().await;
    // The error has the address in it.
    let response = response.map_err(|_| DownloadError::Unavailable)?;
    let status = response.status();
    if status == StatusCode::OK {
        return Ok(read(response, MAX_SIZE).await?.into());
    }
    tracing::warn!(
        status = status.as_u16(),
        "the link to an attached file does not work"
    );
    match status.is_server_error() {
        true => Err(DownloadError::Unavailable),
        false => Err(DownloadError::Refused),
    }
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use axum::{Router, response::Redirect, routing};
    use tokio::{
        net::TcpListener,
        time::{Instant, pause},
    };

    use super::*;

    #[test]
    fn only_plain_links_of_openai_are_accepted() {
        for link in [
            "https://files.oaiusercontent.com/file-1?sig=a%2Fb",
            "https://files.oaiusercontent.com:443/file-1",
            "https://FILES.OAIUSERCONTENT.COM/file-1",
            "https://a.b.oaiusercontent.com/file-1",
            "https://oaiusercontent.com/file-1",
        ] {
            assert!(accepted(link).is_some(), "{link}");
        }
        for link in [
            "",
            "files.oaiusercontent.com/file-1",
            "http://files.oaiusercontent.com/file-1",
            "ftp://files.oaiusercontent.com/file-1",
            "file:///etc/passwd",
            "https://files.oaiusercontent.com:8443/file-1",
            "https://files.oaiusercontent.com:80/file-1",
            "https://example.com/file-1",
            "https://example.com/files.oaiusercontent.com",
            "https://example.com\\@files.oaiusercontent.com/file-1",
            "https://evil-oaiusercontent.com/file-1",
            "https://oaiusercontent.com.example.com/file-1",
            "https://files.oaiusercontent.com./file-1",
            "https://user@files.oaiusercontent.com/file-1",
            "https://user:password@files.oaiusercontent.com/file-1",
            "https://:password@files.oaiusercontent.com/file-1",
            "https://files.oaiusercontent.com@example.com/file-1",
            "https://files.oaiusercontent.com/file-1#part",
            "https://files.oaiusercontent.com/file-1#",
            "https://127.0.0.1/file-1",
            "https://1.1.1.1/file-1",
            "https://[::1]/file-1",
        ] {
            assert!(accepted(link).is_none(), "{link}");
        }
    }

    /// Reads from a local server under a name that no DNS knows.
    async fn get_local(path: &str) -> Downloaded {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let routes = Router::new()
            .route("/full", routing::get(async || vec![b'x'; MAX_SIZE]))
            .route("/large", routing::get(async || vec![b'x'; MAX_SIZE + 1]))
            .route("/empty", routing::get(""))
            .route("/redirect", routing::get(Redirect::temporary("/full")))
            .route("/part", routing::get((StatusCode::PARTIAL_CONTENT, "x")))
            .route("/expired", routing::get(StatusCode::FORBIDDEN))
            .route("/broken", routing::get(StatusCode::BAD_GATEWAY))
            .route("/stalled", routing::get(pending::<()>));
        tokio::spawn(async { axum::serve(listener, routes).await });
        let url = format!("http://pinned.invalid:{}{path}", address.port());
        get(url.parse().unwrap(), &[address]).await
    }

    #[tokio::test]
    async fn only_a_whole_answer_with_a_file_is_read() {
        use DownloadError::*;
        for (path, expected) in [
            ("/full", Ok(MAX_SIZE)),
            // The caller refuses it, like any other empty file.
            ("/empty", Ok(0)),
            ("/large", Err(TooLarge)),
            ("/redirect", Err(Refused)),
            ("/part", Err(Refused)),
            ("/expired", Err(Refused)),
            ("/broken", Err(Unavailable)),
        ] {
            let size = get_local(path).await.map(|content| content.len());
            assert_eq!(size, expected, "{path}");
        }
    }

    #[tokio::test]
    async fn a_download_that_does_not_end_is_given_up() {
        // The clock jumps to the next timer whenever there is nothing else to do.
        pause();
        let asked = Instant::now();
        let given_up = in_time(get_local("/stalled")).await;
        assert_eq!(given_up.unwrap_err(), DownloadError::Unavailable);
        assert!(asked.elapsed() >= TIMEOUT);
    }

    #[tokio::test]
    async fn the_own_network_is_never_reached() {
        let refused = from_internet()("https://localhost/file-1".parse().unwrap()).await;
        assert_eq!(refused.unwrap_err(), DownloadError::Refused);
    }
}

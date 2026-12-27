//! Sends a message to the address of a webhook.

use std::{net::SocketAddr, pin::Pin, sync::Arc, time::Duration};

use axum::http::{StatusCode, header::CONTENT_TYPE};
use url::Url;

use super::{Failure, client, read, resolve, within};

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_ANSWER: usize = 4 * 1024;

#[derive(Clone)]
pub struct Message {
    pub url: Url,
    pub headers: Vec<(&'static str, String)>,
    /// JSON, sent exactly as it is because it is signed.
    pub body: Vec<u8>,
    pub read_answer: bool,
}

#[derive(Clone)]
pub struct Answer {
    pub status: StatusCode,
    /// Read only for a success, and only if the message asks for it.
    pub body: Vec<u8>,
}

pub type Posted = Result<Answer, Failure>;
/// A value, so that tests can answer without the internet.
pub type Post = Arc<dyn Fn(Message) -> Pin<Box<dyn Future<Output = Posted> + Send>> + Send + Sync>;

pub fn to_internet() -> Post {
    Arc::new(|message| Box::pin(within(TIMEOUT, resolve_and_send(message))))
}

async fn resolve_and_send(message: Message) -> Posted {
    let addresses = resolve(&message.url).await?;
    send(message, &addresses).await
}

async fn send(message: Message, addresses: &[SocketAddr]) -> Posted {
    let client = client(&message.url, addresses)?;
    let mut request = client
        .post(message.url)
        .header(CONTENT_TYPE, "application/json");
    for (name, value) in message.headers {
        request = request.header(name, value);
    }
    let response = request.body(message.body).send().await;
    let response = response.map_err(|_| Failure::Unreachable)?;
    let status = response.status();
    let body = match message.read_answer && status.is_success() {
        true => read(response, MAX_ANSWER).await?,
        false => Vec::new(),
    };
    Ok(Answer { status, body })
}

#[cfg(test)]
mod tests {
    use axum::{Router, http::HeaderMap, response::Redirect, routing};
    use tokio::net::TcpListener;

    use super::*;

    fn message(url: &str, read_answer: bool) -> Message {
        Message {
            url: url.parse().unwrap(),
            headers: vec![("webhook-id", "evt_1".to_owned())],
            body: br#"{"a": 1}"#.to_vec(),
            read_answer,
        }
    }

    /// Sends to a local server under a name that no DNS knows.
    async fn send_local(path: &str, read_answer: bool) -> Posted {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let echo = async |headers: HeaderMap, body: String| {
            let header = |name| headers[name].to_str().unwrap().to_owned();
            format!("{} {} {body}", header("content-type"), header("webhook-id"))
        };
        let routes = Router::new()
            .route("/echo", routing::post(echo))
            .route("/long", routing::post("x".repeat(MAX_ANSWER + 1)))
            .route("/redirect", routing::post(Redirect::temporary("/echo")));
        tokio::spawn(async { axum::serve(listener, routes).await });
        let url = format!("http://pinned.invalid:{}{path}", address.port());
        send(message(&url, read_answer), &[address]).await
    }

    #[tokio::test]
    async fn sends_the_exact_bytes_and_reads_only_what_is_asked() {
        let answer = send_local("/echo", true).await.unwrap();
        assert_eq!(answer.body, br#"application/json evt_1 {"a": 1}"#);
        assert!(send_local("/echo", false).await.unwrap().body.is_empty());
        assert_eq!(
            send_local("/long", true).await.err(),
            Some(Failure::AnswerTooLong)
        );
        assert_eq!(
            send_local("/long", false).await.unwrap().status,
            StatusCode::OK
        );
        let redirected = send_local("/redirect", true).await.unwrap();
        assert_eq!(redirected.status, StatusCode::TEMPORARY_REDIRECT);
    }

    #[tokio::test]
    async fn the_own_network_is_never_reached() {
        let post = to_internet();
        for url in [
            "https://localhost/hook",
            "https://127.0.0.1/hook",
            "https://169.254.169.254/hook",
            "https://[::1]/hook",
            "https://[::ffff:127.0.0.1]/hook",
            "https://[fd00::1]/hook",
            "https://localhost./hook",
            "https://example.com./hook",
        ] {
            let refused = post(message(url, true)).await.err();
            assert_eq!(refused, Some(Failure::NotPublic), "{url}");
        }
    }
}

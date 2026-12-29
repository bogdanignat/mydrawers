//! Talks to an S3-compatible server with path-style addresses. The operator has chosen its address,
//! which can be in a private network, so the address rules of `outbound` do not apply.

use std::time::Duration;

use axum::http::{Method, StatusCode, header::AUTHORIZATION};
use openidconnect::reqwest::{self, Client, Response, redirect::Policy};

use super::{Error, sigv4};
use crate::{
    config::S3Config,
    db,
    outbound::{self, Failure},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// For everything, up to the last byte of the answer.
const TIMEOUT: Duration = Duration::from_secs(60);

pub struct S3Client {
    http: Client,
    config: S3Config,
}

impl S3Client {
    pub fn new(config: S3Config) -> Result<Self, reqwest::Error> {
        let http = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TIMEOUT)
            .build()?;
        Ok(Self { http, config })
    }

    pub async fn put(&self, key: &str, bytes: Vec<u8>) -> Result<(), Error> {
        let status = self.send(Method::PUT, key, bytes).await?.status();
        match status.is_success() {
            true => Ok(()),
            false => Err(Error::Refused(status)),
        }
    }

    pub async fn get(&self, key: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, Error> {
        let response = self.send(Method::GET, key, Vec::new()).await?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Ok(None),
            status => return Err(Error::Refused(status)),
        }
        let announced = response.content_length();
        if announced.is_some_and(|length| length > max_bytes as u64) {
            return Err(Error::TooLarge);
        }
        match outbound::read(response, max_bytes).await {
            Ok(bytes) => Ok(Some(bytes)),
            Err(Failure::AnswerTooLong) => Err(Error::TooLarge),
            Err(_) => Err(Error::Unreachable),
        }
    }

    pub async fn delete(&self, key: &str) -> Result<(), Error> {
        let status = self.send(Method::DELETE, key, Vec::new()).await?.status();
        match status.is_success() || status == StatusCode::NOT_FOUND {
            true => Ok(()),
            false => Err(Error::Refused(status)),
        }
    }

    async fn send(&self, method: Method, key: &str, body: Vec<u8>) -> Result<Response, Error> {
        let mut url = self.config.endpoint.clone();
        url.set_path(&format!("/{}/{key}", self.config.bucket));
        let date = sigv4::amz_date(db::now());
        let payload_hash = sigv4::sha256_hex(&body);
        let signed = sigv4::Request {
            method: method.as_str(),
            path: url.path(),
            headers: &[
                ("host", url.authority()),
                ("x-amz-content-sha256", &payload_hash),
                ("x-amz-date", &date),
            ],
            payload_hash: &payload_hash,
        };
        let authorization = sigv4::authorization(&self.config, &date, &signed);
        let request = self
            .http
            .request(method, url)
            .header(AUTHORIZATION, authorization)
            .header("x-amz-content-sha256", payload_hash)
            .header("x-amz-date", date)
            .body(body);
        request.send().await.map_err(|_| Error::Unreachable)
    }
}

#[cfg(test)]
mod tests {
    use axum::{Router, response::Redirect, routing::any};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;
    use crate::secret::Secret;

    const MAX: usize = 1024;

    fn client(listener: &TcpListener) -> S3Client {
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        S3Client::new(S3Config {
            endpoint: endpoint.parse().unwrap(),
            bucket: "bucket".to_owned(),
            region: "us-east-1".to_owned(),
            access_key_id: "id".to_owned(),
            secret_access_key: Secret::new("secret".to_owned()),
        })
        .unwrap()
    }

    #[tokio::test]
    async fn redirects_errors_and_large_files_are_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = client(&listener);
        let routes = Router::new()
            .route("/bucket/full", any("x".repeat(MAX)))
            .route("/bucket/large", any("x".repeat(MAX + 1)))
            .route("/bucket/moved", any(Redirect::temporary("/bucket/full")))
            .route("/bucket/denied", any(StatusCode::FORBIDDEN));
        tokio::spawn(async { axum::serve(listener, routes).await });

        let full = client.get("full", MAX).await.unwrap();
        assert_eq!(full.unwrap().len(), MAX);
        assert_eq!(client.get("large", MAX).await, Err(Error::TooLarge));
        for (key, status) in [
            ("moved", StatusCode::TEMPORARY_REDIRECT),
            ("denied", StatusCode::FORBIDDEN),
        ] {
            let refused = Error::Refused(status);
            assert_eq!(client.put(key, vec![1]).await, Err(refused), "{key}");
            assert_eq!(client.get(key, MAX).await, Err(refused), "{key}");
            assert_eq!(client.delete(key).await, Err(refused), "{key}");
        }

        assert_eq!(client.get("missing", MAX).await, Ok(None));
        assert_eq!(client.delete("missing").await, Ok(()));
        let missing_bucket = Error::Refused(StatusCode::NOT_FOUND);
        assert_eq!(client.put("missing", vec![1]).await, Err(missing_bucket));
    }

    #[tokio::test]
    async fn the_limit_also_applies_without_an_announced_length() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = client(&listener);
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = stream.read(&mut [0; 4096]).await;
            let answer = format!("HTTP/1.1 200 OK\r\n\r\n{}", "x".repeat(MAX + 1));
            let _ = stream.write_all(answer.as_bytes()).await;
        });
        assert_eq!(client.get("large", MAX).await, Err(Error::TooLarge));
    }
}

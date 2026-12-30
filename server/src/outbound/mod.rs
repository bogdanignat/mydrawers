//! Requests to addresses that a stranger has chosen. They must never reach the server's own network,
//! so all of them go through here.

mod address;
pub mod download;
pub mod webhook;

use std::{net::SocketAddr, time::Duration};

use openidconnect::reqwest::{Client, Response, redirect::Policy};
use tokio::{net::lookup_host, time::timeout};
use url::Url;

use address::is_public;

const USER_AGENT: &str = concat!("mydrawers/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The host has an address that is not on the internet.
    NotPublic,
    /// Also if the name is not known.
    Unreachable,
    Timeout,
    AnswerTooLong,
}

/// `limit` is for everything, from the name lookup to the last byte.
pub async fn within<T>(
    limit: Duration,
    request: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    let answered = timeout(limit, request).await;
    answered.unwrap_or(Err(Failure::Timeout))
}

pub async fn resolve(url: &Url) -> Result<Vec<SocketAddr>, Failure> {
    let host = url.host_str().ok_or(Failure::NotPublic)?;
    // With a final dot a name can pass for another one than it is.
    if host.ends_with('.') {
        return Err(Failure::NotPublic);
    }
    // Only without its brackets is an IPv6 address not looked up as a name.
    let host = host.trim_matches(['[', ']']);
    let found = lookup_host((host, 443)).await;
    let addresses: Vec<_> = found.map_err(|_| Failure::Unreachable)?.collect();
    if addresses.is_empty() {
        return Err(Failure::Unreachable);
    }
    if !addresses.iter().all(|address| is_public(address.ip())) {
        return Err(Failure::NotPublic);
    }
    Ok(addresses)
}

/// Connects only to `addresses`, from `resolve`: a second lookup could give others than the checked
/// ones.
pub fn client(url: &Url, addresses: &[SocketAddr]) -> Result<Client, Failure> {
    let host = url.host_str().ok_or(Failure::NotPublic)?;
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .resolve_to_addrs(host, addresses)
        .user_agent(USER_AGENT)
        .build()
        .map_err(|_| Failure::Unreachable)
}

pub async fn read(mut response: Response, max_size: usize) -> Result<Vec<u8>, Failure> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Unreachable)? {
        if body.len() + chunk.len() > max_size {
            return Err(Failure::AnswerTooLong);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

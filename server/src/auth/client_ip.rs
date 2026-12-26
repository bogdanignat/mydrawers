use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use anyhow::Context;
use axum::{
    extract::{ConnectInfo, FromRequestParts},
    http::{HeaderMap, HeaderName, request::Parts},
};

use crate::{AppState, error::AppError};

/// The client as the rate limit counts it: an IPv4 address or an IPv6 /64 network.
pub struct ClientIp(pub String);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let ConnectInfo(peer) = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .context("the connection address is missing")?;
        let trusted = state.config.client_ip_header.as_ref();
        let ip = trusted.and_then(|name| single_ip(&parts.headers, name));
        Ok(Self(network(ip.unwrap_or(peer.ip()))))
    }
}

/// A repeated header is refused: the client may have sent one of them.
fn single_ip(headers: &HeaderMap, name: &HeaderName) -> Option<IpAddr> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    value.to_str().ok()?.trim().parse().ok()
}

/// One IPv6 customer usually gets a whole /64, so its addresses count as one.
fn network(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => {
            let network = Ipv6Addr::from_bits(ip.to_bits() & (u128::MAX << 64));
            format!("{network}/64")
        }
    }
}

use axum::http::{
    HeaderMap, HeaderName,
    header::{COOKIE, SET_COOKIE},
};

use crate::config::Config;

/// A `Set-Cookie` header; a `max_age` of 0 removes the cookie.
pub fn set(config: &Config, name: &str, value: &str, max_age: i64) -> (HeaderName, String) {
    let prefix = prefix(config);
    let secure = if config.is_https() { "; Secure" } else { "" };
    let cookie = format!(
        "{prefix}{name}={value}; Max-Age={max_age}; Path=/; HttpOnly; SameSite=Lax{secure}"
    );
    (SET_COOKIE, cookie)
}

pub fn get<'a>(config: &Config, headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(full_name, _)| full_name.strip_prefix(prefix(config)) == Some(name))
        .map(|(_, value)| value)
}

/// Browsers accept the `__Host-` prefix only on a `Secure` cookie, so plain http goes without it.
fn prefix(config: &Config) -> &'static str {
    match config.is_https() {
        true => "__Host-",
        false => "",
    }
}

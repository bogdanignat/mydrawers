use std::{
    env::VarError,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    path::PathBuf,
};

use url::{Host, Url};

#[derive(Debug)]
pub struct Config {
    pub modules: Vec<Module>,
    pub bind: SocketAddr,
    pub database_path: PathBuf,
    /// Origin only, without a trailing slash.
    pub public_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Module {
    Notes,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not valid UTF-8")]
    NotUnicode(&'static str),
    #[error("MYDRAWERS_MODULES: unknown module `{0}` (available: notes)")]
    UnknownModule(String),
    #[error("MYDRAWERS_BIND: `{0}` is not an IP address with a port, e.g. 0.0.0.0:8080")]
    InvalidBind(String),
    #[error("MYDRAWERS_PUBLIC_URL: {0}")]
    InvalidPublicUrl(&'static str),
}

impl Config {
    /// Takes the variable lookup as an argument, so tests never touch the process environment.
    pub fn from_env(
        get: impl Fn(&'static str) -> Result<String, VarError>,
    ) -> Result<Self, ConfigError> {
        // Blank counts as unset: `NAME=` in an env file means "use the default".
        let read = |name, default: &str| match get(name) {
            Ok(value) if !value.trim().is_empty() => Ok(value.trim().to_owned()),
            Ok(_) | Err(VarError::NotPresent) => Ok(default.to_owned()),
            Err(VarError::NotUnicode(_)) => Err(ConfigError::NotUnicode(name)),
        };

        Ok(Self {
            modules: parse_modules(&read("MYDRAWERS_MODULES", "notes")?)?,
            bind: parse_bind(&read("MYDRAWERS_BIND", "0.0.0.0:8080")?)?,
            database_path: read("MYDRAWERS_DATABASE_PATH", "/data/mydrawers.db")?.into(),
            public_url: parse_public_url(&read("MYDRAWERS_PUBLIC_URL", "http://localhost:8080")?)?,
        })
    }
}

fn parse_modules(value: &str) -> Result<Vec<Module>, ConfigError> {
    value
        .split(',')
        .map(|name| match name.trim() {
            "notes" => Ok(Module::Notes),
            unknown => Err(ConfigError::UnknownModule(unknown.to_owned())),
        })
        .collect()
}

fn parse_bind(value: &str) -> Result<SocketAddr, ConfigError> {
    value
        .parse()
        .map_err(|_| ConfigError::InvalidBind(value.to_owned()))
}

fn parse_public_url(value: &str) -> Result<String, ConfigError> {
    // The value itself is never echoed: a rejected URL may contain a password.
    let invalid = |reason| Err(ConfigError::InvalidPublicUrl(reason));

    let Ok(url) = Url::parse(value) else {
        return invalid("not a valid URL");
    };
    if !matches!(url.scheme(), "http" | "https") {
        return invalid("only http and https are supported");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return invalid("must not contain a username or password");
    }
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return invalid("must be an origin only, without path, query or fragment");
    }
    if url.scheme() == "http" && !is_loopback(url.host()) {
        return invalid("http is allowed only for localhost, 127.0.0.1 and [::1]; use https");
    }
    Ok(url.origin().ascii_serialization())
}

fn is_loopback(host: Option<Host<&str>>) -> bool {
    match host {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip == Ipv4Addr::LOCALHOST,
        Some(Host::Ipv6(ip)) => ip == Ipv6Addr::LOCALHOST,
        None => false,
    }
}

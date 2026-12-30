use std::{
    env::VarError,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    path::PathBuf,
    time::Duration,
};

use axum::http::HeaderName;
use url::{Host, Url};

use crate::secret::Secret;

#[derive(Debug)]
pub struct Config {
    /// At least one, each only once.
    pub modules: Vec<Module>,
    pub bind: SocketAddr,
    pub database_path: PathBuf,
    /// Origin only, without a trailing slash.
    pub public_url: String,
    /// Header in which a trusted proxy puts the client's address.
    pub client_ip_header: Option<HeaderName>,
    /// Used only while there are no users; validated then.
    pub admin_email: Option<String>,
    pub admin_password: Option<Secret>,
    /// Used only by `mydrawers mcp`.
    pub mcp_token: Option<Secret>,
    /// Sign-in with Google is offered only when this is set.
    pub google: Option<GoogleConfig>,
    /// Lets OAuth clients register themselves, for those that have no metadata document.
    pub oauth_dcr: bool,
    /// Litestream replicates the database and runs its checkpoints.
    pub litestream: bool,
    /// Where the content of files is kept.
    pub s3: Option<StorageConfig>,
}

#[derive(Debug, Clone)]
pub struct GoogleConfig {
    pub client_id: String,
    pub client_secret: Secret,
    /// Always `GOOGLE_ISSUER`, except in tests.
    pub issuer: String,
    /// Always `GOOGLE_METADATA_LIFETIME`, except in tests.
    pub metadata_lifetime: Duration,
}

#[derive(Debug, Clone)]
pub struct StorageConfig {
    pub s3: S3Config,
    /// How large the files in all drawers of a user can be together.
    pub quota_gb: i64,
}

#[derive(Debug, Clone)]
pub struct S3Config {
    /// Origin only. Plain http is allowed: the server can be in the same private network.
    pub endpoint: Url,
    pub bucket: String,
    pub region: String,
    pub access_key_id: String,
    pub secret_access_key: Secret,
}

const GOOGLE_ISSUER: &str = "https://accounts.google.com";
/// Google announces new signing keys long before it uses them.
const GOOGLE_METADATA_LIFETIME: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Module {
    Notes,
    Tasks,
    Drawers,
}

impl Module {
    pub const ALL: [Self; 3] = [Self::Notes, Self::Tasks, Self::Drawers];

    /// In `MYDRAWERS_MODULES`, in the names of scopes and in forms.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Notes => "notes",
            Self::Tasks => "tasks",
            Self::Drawers => "drawers",
        }
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not valid UTF-8")]
    NotUnicode(&'static str),
    #[error("MYDRAWERS_MODULES: unknown module `{0}` (available: notes, tasks, drawers)")]
    UnknownModule(String),
    #[error("MYDRAWERS_BIND: `{0}` is not an IP address with a port, e.g. 0.0.0.0:8080")]
    InvalidBind(String),
    #[error("MYDRAWERS_PUBLIC_URL: {0}")]
    InvalidPublicUrl(&'static str),
    #[error(
        "MYDRAWERS_CLIENT_IP_HEADER: required with an https MYDRAWERS_PUBLIC_URL, otherwise all \
         users would share the proxy's address in the login limit; set the header in which your \
         proxy sends the client's address, e.g. CF-Connecting-IP, or `none`"
    )]
    MissingClientIpHeader,
    #[error("MYDRAWERS_CLIENT_IP_HEADER: `{0}` is not a header name")]
    InvalidClientIpHeader(String),
    #[error("set both GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET, or neither")]
    IncompleteGoogle,
    #[error("MYDRAWERS_OAUTH_DCR: `{0}` is neither true nor false")]
    InvalidOauthDcr(String),
    #[error(
        "set all of MYDRAWERS_S3_ENDPOINT, MYDRAWERS_S3_BUCKET, MYDRAWERS_S3_ACCESS_KEY_ID and \
         MYDRAWERS_S3_SECRET_ACCESS_KEY, or no MYDRAWERS_S3_* variable"
    )]
    IncompleteS3,
    #[error("MYDRAWERS_S3_ENDPOINT: {0}")]
    InvalidS3Endpoint(&'static str),
    #[error("MYDRAWERS_S3_BUCKET: `{0}` is not a bucket name")]
    InvalidS3Bucket(String),
    #[error("MYDRAWERS_S3_REGION: `{0}` is not a region, e.g. us-east-1 or auto")]
    InvalidS3Region(String),
    #[error("MYDRAWERS_FILES_QUOTA_GB: `{0}` is not a whole number from 1 to 1000")]
    InvalidFilesQuota(String),
}

impl Config {
    /// Takes the variable lookup as an argument, so tests never touch the process environment.
    pub fn from_env(
        get: impl Fn(&'static str) -> Result<String, VarError>,
    ) -> Result<Self, ConfigError> {
        // Empty counts as unset: `NAME=` in an env file means "use the default".
        let read_exact = |name| match get(name) {
            Ok(value) => Ok(Some(value).filter(|value| !value.is_empty())),
            Err(VarError::NotPresent) => Ok(None),
            Err(VarError::NotUnicode(_)) => Err(ConfigError::NotUnicode(name)),
        };
        let read = |name| {
            let value = read_exact(name)?.map(|value| value.trim().to_owned());
            Ok(value.filter(|value| !value.is_empty()))
        };
        let read_or = |name, default: &str| Ok(read(name)?.unwrap_or_else(|| default.to_owned()));

        let modules = parse_modules(&read_or("MYDRAWERS_MODULES", "notes,tasks,drawers")?)?;
        let public_url =
            parse_public_url(&read_or("MYDRAWERS_PUBLIC_URL", "http://localhost:8080")?)?;
        let client_ip_header =
            parse_client_ip_header(read("MYDRAWERS_CLIENT_IP_HEADER")?, is_https(&public_url))?;
        let quota_gb = parse_files_quota(&read_or("MYDRAWERS_FILES_QUOTA_GB", "2")?)?;
        let s3 = parse_s3(
            read("MYDRAWERS_S3_ENDPOINT")?,
            read("MYDRAWERS_S3_BUCKET")?,
            read("MYDRAWERS_S3_REGION")?,
            read("MYDRAWERS_S3_ACCESS_KEY_ID")?,
            read("MYDRAWERS_S3_SECRET_ACCESS_KEY")?,
        )?;

        Ok(Self {
            modules,
            bind: parse_bind(&read_or("MYDRAWERS_BIND", "0.0.0.0:8080")?)?,
            database_path: read_or("MYDRAWERS_DATABASE_PATH", "/data/mydrawers.db")?.into(),
            public_url,
            client_ip_header,
            admin_email: read("MYDRAWERS_ADMIN_EMAIL")?,
            // Not trimmed: spaces are part of a password.
            admin_password: read_exact("MYDRAWERS_ADMIN_PASSWORD")?.map(Secret::new),
            mcp_token: read("MYDRAWERS_TOKEN")?.map(Secret::new),
            google: parse_google(read("GOOGLE_CLIENT_ID")?, read("GOOGLE_CLIENT_SECRET")?)?,
            oauth_dcr: parse_oauth_dcr(read("MYDRAWERS_OAUTH_DCR")?)?,
            // Not trimmed: the container's entrypoint also counts any non-empty value as set.
            litestream: read_exact("LITESTREAM_BUCKET")?.is_some(),
            s3: s3.map(|s3| StorageConfig { s3, quota_gb }),
        })
    }

    pub fn is_https(&self) -> bool {
        is_https(&self.public_url)
    }

    /// The address that users give to their MCP client, and the resource that OAuth protects.
    pub fn mcp_url(&self) -> String {
        format!("{}/mcp", self.public_url)
    }
}

fn is_https(origin: &str) -> bool {
    origin.starts_with("https://")
}

fn parse_modules(value: &str) -> Result<Vec<Module>, ConfigError> {
    let named = value.split(',').map(|name| {
        let name = name.trim();
        let module = Module::ALL.into_iter().find(|one| one.as_str() == name);
        module.ok_or_else(|| ConfigError::UnknownModule(name.to_owned()))
    });
    let mut modules = named.collect::<Result<Vec<_>, _>>()?;
    modules.sort();
    modules.dedup();
    Ok(modules)
}

fn parse_bind(value: &str) -> Result<SocketAddr, ConfigError> {
    value
        .parse()
        .map_err(|_| ConfigError::InvalidBind(value.to_owned()))
}

fn parse_public_url(value: &str) -> Result<String, ConfigError> {
    let url = parse_origin(value).map_err(ConfigError::InvalidPublicUrl)?;
    if url.scheme() == "http" && !is_loopback(url.host()) {
        return Err(ConfigError::InvalidPublicUrl(
            "http is allowed only for localhost, 127.0.0.1 and [::1]; use https",
        ));
    }
    Ok(url.origin().ascii_serialization())
}

/// The error never echoes the value: a rejected URL may contain a password.
fn parse_origin(value: &str) -> Result<Url, &'static str> {
    let url = Url::parse(value).map_err(|_| "not a valid URL")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https are supported");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("must not contain a username or password");
    }
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err("must be an origin only, without path, query or fragment");
    }
    Ok(url)
}

/// On plain http there is no proxy in front, so the connection address is already the client's.
fn parse_client_ip_header(
    value: Option<String>,
    https: bool,
) -> Result<Option<HeaderName>, ConfigError> {
    match value {
        None if https => Err(ConfigError::MissingClientIpHeader),
        None => Ok(None),
        Some(value) if value == "none" => Ok(None),
        Some(value) => match value.parse() {
            Ok(name) => Ok(Some(name)),
            Err(_) => Err(ConfigError::InvalidClientIpHeader(value)),
        },
    }
}

fn parse_google(
    client_id: Option<String>,
    client_secret: Option<String>,
) -> Result<Option<GoogleConfig>, ConfigError> {
    match (client_id, client_secret) {
        (Some(client_id), Some(client_secret)) => Ok(Some(GoogleConfig {
            client_id,
            client_secret: Secret::new(client_secret),
            issuer: GOOGLE_ISSUER.to_owned(),
            metadata_lifetime: GOOGLE_METADATA_LIFETIME,
        })),
        (None, None) => Ok(None),
        _ => Err(ConfigError::IncompleteGoogle),
    }
}

fn parse_oauth_dcr(value: Option<String>) -> Result<bool, ConfigError> {
    match value.as_deref() {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(other) => Err(ConfigError::InvalidOauthDcr(other.to_owned())),
    }
}

fn parse_s3(
    endpoint: Option<String>,
    bucket: Option<String>,
    region: Option<String>,
    access_key_id: Option<String>,
    secret_access_key: Option<String>,
) -> Result<Option<S3Config>, ConfigError> {
    match (endpoint, bucket, access_key_id, secret_access_key) {
        (Some(endpoint), Some(bucket), Some(access_key_id), Some(secret_access_key)) => {
            Ok(Some(S3Config {
                endpoint: parse_origin(&endpoint).map_err(ConfigError::InvalidS3Endpoint)?,
                bucket: parse_s3_bucket(bucket)?,
                region: parse_s3_region(region.unwrap_or_else(|| "us-east-1".to_owned()))?,
                access_key_id,
                secret_access_key: Secret::new(secret_access_key),
            }))
        }
        (None, None, None, None) if region.is_none() => Ok(None),
        _ => Err(ConfigError::IncompleteS3),
    }
}

fn parse_s3_bucket(value: String) -> Result<String, ConfigError> {
    let alphanumeric = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9');
    let valid = match value.as_bytes() {
        [first, middle @ .., last] => {
            (1..=61).contains(&middle.len())
                && alphanumeric(*first)
                && alphanumeric(*last)
                && middle
                    .iter()
                    .all(|&byte| alphanumeric(byte) || b".-".contains(&byte))
        }
        _ => false,
    };
    match valid {
        true => Ok(value),
        false => Err(ConfigError::InvalidS3Bucket(value)),
    }
}

fn parse_s3_region(value: String) -> Result<String, ConfigError> {
    let allowed = |byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-');
    match (1..=32).contains(&value.len()) && value.bytes().all(allowed) {
        true => Ok(value),
        false => Err(ConfigError::InvalidS3Region(value)),
    }
}

fn parse_files_quota(value: &str) -> Result<i64, ConfigError> {
    let quota_gb = value.parse().ok().filter(|gb| (1..=1000).contains(gb));
    quota_gb.ok_or_else(|| ConfigError::InvalidFilesQuota(value.to_owned()))
}

pub fn is_loopback(host: Option<Host<&str>>) -> bool {
    match host {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip == Ipv4Addr::LOCALHOST,
        Some(Host::Ipv6(ip)) => ip == Ipv6Addr::LOCALHOST,
        None => false,
    }
}

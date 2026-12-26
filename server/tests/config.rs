use std::{env::VarError, ffi::OsString, path::Path};

use mydrawers::config::{Config, ConfigError, Module, is_loopback};
use url::Url;

fn config_with(name: &str, value: &str) -> Result<Config, ConfigError> {
    config_with_all(&[(name, value)])
}

fn config_with_all(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
    Config::from_env(|name| {
        let var = vars.iter().find(|(key, _)| *key == name);
        var.map(|(_, value)| value.to_string())
            .ok_or(VarError::NotPresent)
    })
}

fn public_url(value: &str) -> Result<String, ConfigError> {
    config_with_all(&[
        ("MYDRAWERS_PUBLIC_URL", value),
        ("MYDRAWERS_CLIENT_IP_HEADER", "none"),
    ])
    .map(|config| config.public_url)
}

#[test]
fn defaults_apply_when_nothing_is_set() {
    let config = Config::from_env(|_| Err(VarError::NotPresent)).unwrap();

    assert_eq!(config.modules, [Module::Notes]);
    assert_eq!(config.bind.to_string(), "0.0.0.0:8080");
    assert_eq!(config.database_path, Path::new("/data/mydrawers.db"));
    assert_eq!(config.public_url, "http://localhost:8080");
    assert_eq!(config.client_ip_header, None);
    assert!(config.admin_email.is_none() && config.admin_password.is_none());
    assert!(!config.litestream && !config.oauth_dcr);
}

#[test]
fn blank_value_means_default() {
    let config = config_with("MYDRAWERS_BIND", " ").unwrap();
    assert_eq!(config.bind.to_string(), "0.0.0.0:8080");
}

#[test]
fn unknown_module_is_rejected() {
    for (value, unknown) in [("notes,tasks", "tasks"), ("Notes", "Notes"), ("notes,", "")] {
        let error = config_with("MYDRAWERS_MODULES", value).unwrap_err();
        assert_eq!(error, ConfigError::UnknownModule(unknown.to_owned()));
    }
}

#[test]
fn invalid_bind_is_rejected() {
    for value in ["8080", "localhost:8080", "0.0.0.0:99999"] {
        let error = config_with("MYDRAWERS_BIND", value).unwrap_err();
        assert_eq!(error, ConfigError::InvalidBind(value.to_owned()));
    }
}

#[test]
fn non_unicode_value_is_rejected() {
    let error = Config::from_env(|_| Err(VarError::NotUnicode(OsString::new()))).unwrap_err();
    assert_eq!(error, ConfigError::NotUnicode("MYDRAWERS_MODULES"));
}

#[test]
fn public_url_is_reduced_to_its_origin() {
    for (value, origin) in [
        ("https://Notes.example.com/", "https://notes.example.com"),
        ("https://example.com:8443", "https://example.com:8443"),
        ("http://localhost:3000", "http://localhost:3000"),
        ("http://127.0.0.1:8080", "http://127.0.0.1:8080"),
        ("http://[::1]:8080", "http://[::1]:8080"),
    ] {
        assert_eq!(public_url(value).unwrap(), origin);
    }
}

#[test]
fn only_this_computer_is_loopback() {
    for (url, expected) in [
        ("http://localhost:8080", true),
        ("http://127.0.0.1:8080", true),
        ("http://[::1]:8080", true),
        ("https://localhost.example.com", false),
        ("http://192.168.1.10", false),
        ("http://[::2]", false),
    ] {
        let parsed = Url::parse(url).unwrap();
        assert_eq!(is_loopback(parsed.host()), expected, "{url}");
    }
}

#[test]
fn invalid_public_url_is_rejected() {
    for value in [
        "example.com",
        "ftp://example.com",
        "https://example.com/app",
        "https://example.com?a=1",
        "https://example.com#top",
        "https://user:secret@example.com",
        "http://example.com",
        "http://localhost.example.com",
        "http://192.168.1.10:8080",
    ] {
        let error = public_url(value).expect_err(value);
        assert!(matches!(error, ConfigError::InvalidPublicUrl(_)));
        assert!(!error.to_string().contains("secret"));
    }
}

#[test]
fn https_requires_a_decision_about_the_client_ip_header() {
    let https = ("MYDRAWERS_PUBLIC_URL", "https://notes.example.com");
    let header = |value| config_with_all(&[https, ("MYDRAWERS_CLIENT_IP_HEADER", value)]);

    for missing in [config_with_all(&[https]), header("")] {
        assert_eq!(missing.unwrap_err(), ConfigError::MissingClientIpHeader);
    }
    assert_eq!(header("none").unwrap().client_ip_header, None);
    let name = header("CF-Connecting-IP").unwrap().client_ip_header;
    assert_eq!(name.unwrap(), "cf-connecting-ip");
    let error = header("not a header").unwrap_err();
    assert_eq!(
        error,
        ConfigError::InvalidClientIpHeader("not a header".to_owned())
    );
}

#[test]
fn admin_password_keeps_its_spaces_and_stays_out_of_debug() {
    let config = config_with("MYDRAWERS_ADMIN_PASSWORD", " with spaces ").unwrap();
    assert!(!format!("{config:?}").contains("with spaces"));
    assert_eq!(config.admin_password.unwrap().expose(), " with spaces ");
    let empty = config_with("MYDRAWERS_ADMIN_PASSWORD", "").unwrap();
    assert!(empty.admin_password.is_none());
}

#[test]
fn litestream_is_on_when_it_has_a_bucket() {
    let litestream = |bucket| config_with("LITESTREAM_BUCKET", bucket).unwrap().litestream;
    assert!(litestream("notes"));
    assert!(litestream(" "));
    assert!(!litestream(""));
}

#[test]
fn mcp_token_is_optional_and_stays_out_of_debug() {
    assert!(
        config_with("MYDRAWERS_TOKEN", "")
            .unwrap()
            .mcp_token
            .is_none()
    );
    let config = config_with("MYDRAWERS_TOKEN", "mdr_example").unwrap();
    assert!(!format!("{config:?}").contains("mdr_example"));
    assert_eq!(config.mcp_token.unwrap().expose(), "mdr_example");
}

#[test]
fn client_registration_is_only_on_or_off() {
    let dcr = |value| config_with("MYDRAWERS_OAUTH_DCR", value).map(|config| config.oauth_dcr);
    assert_eq!(dcr("true"), Ok(true));
    assert_eq!((dcr("false"), dcr("")), (Ok(false), Ok(false)));
    for value in ["1", "TRUE", "yes"] {
        let error = ConfigError::InvalidOauthDcr(value.to_owned());
        assert_eq!(dcr(value), Err(error));
    }
}

#[test]
fn google_needs_both_variables() {
    let id = ("GOOGLE_CLIENT_ID", "client-id");
    let secret = ("GOOGLE_CLIENT_SECRET", "client-secret");
    let google = |vars: &[_]| config_with_all(vars).map(|config| config.google);

    assert!(google(&[]).unwrap().is_none());
    // Docker compose passes unset variables as empty.
    let empty = [("GOOGLE_CLIENT_ID", ""), ("GOOGLE_CLIENT_SECRET", "")];
    assert!(google(&empty).unwrap().is_none());
    for vars in [&[id][..], &[secret], &[id, empty[1]]] {
        assert_eq!(google(vars).unwrap_err(), ConfigError::IncompleteGoogle);
    }

    let google = google(&[id, secret]).unwrap().unwrap();
    assert_eq!(google.issuer, "https://accounts.google.com");
    assert_eq!(google.client_secret.expose(), "client-secret");
    assert!(!format!("{google:?}").contains("client-secret"));
}

use std::{env::VarError, ffi::OsString, path::Path};

use mydrawers::config::{Config, ConfigError, Module};

fn config_with(name: &str, value: &str) -> Result<Config, ConfigError> {
    Config::from_env(|key| match key == name {
        true => Ok(value.to_owned()),
        false => Err(VarError::NotPresent),
    })
}

fn public_url(value: &str) -> Result<String, ConfigError> {
    config_with("MYDRAWERS_PUBLIC_URL", value).map(|config| config.public_url)
}

#[test]
fn defaults_apply_when_nothing_is_set() {
    let config = Config::from_env(|_| Err(VarError::NotPresent)).unwrap();

    assert_eq!(config.modules, [Module::Notes]);
    assert_eq!(config.bind.to_string(), "0.0.0.0:8080");
    assert_eq!(config.database_path, Path::new("/data/mydrawers.db"));
    assert_eq!(config.public_url, "http://localhost:8080");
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

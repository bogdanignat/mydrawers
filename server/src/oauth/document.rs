//! Client ID Metadata Documents: the client's id is the address of a JSON file that describes it.

use serde::Deserialize;
use url::{Host, Url};

use super::{client::clean_name, redirect_uri};
use crate::{
    db::now,
    repo::oauth_clients::{Client, ClientKind, RedirectUris},
};

#[derive(Deserialize)]
struct Document {
    client_id: String,
    client_name: Option<String>,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: Option<String>,
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
    grant_types: Option<Vec<String>>,
    response_types: Option<Vec<String>>,
}

/// The address to read, if the id is one. This server's own address is refused: it would call itself.
pub fn url(client_id: &str, public_url: &str) -> Option<Url> {
    let url = Url::parse(client_id).ok()?;
    let own = Url::parse(public_url).ok()?;
    let Some(Host::Domain(host)) = url.host() else {
        return None;
    };
    let valid = url.scheme() == "https"
        && url.path() != "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && !host.ends_with('.')
        && own.host_str() != Some(host)
        // The parser resolves `..` and corrects much else, but ids are compared as they are written.
        && url.as_str() == client_id;
    valid.then_some(url)
}

/// `None` if the document is not valid, is about another client or needs what this server lacks.
pub fn parse(client_id: &str, body: &[u8]) -> Option<Client> {
    let document: Document = serde_json::from_slice(body).ok()?;
    // Some clients offer more methods, but name another one as their first choice.
    let methods = document.token_endpoint_auth_methods_supported.or(document
        .token_endpoint_auth_method
        .map(|method| vec![method]));
    let offers = |list: Option<Vec<String>>, needed: &str| {
        list.is_none_or(|list| list.iter().any(|value| value == needed))
    };
    let compatible = document.client_id == client_id
        && offers(methods, "none")
        && offers(document.grant_types, "authorization_code")
        && offers(document.response_types, "code");

    // The document is for all servers, so it can also have addresses that only others accept.
    let mut redirect_uris = document.redirect_uris;
    redirect_uris.retain(|uri| redirect_uri::parse(uri).is_some());
    (compatible && !redirect_uris.is_empty()).then(|| Client {
        client_id: client_id.to_owned(),
        kind: ClientKind::Cimd,
        name: clean_name(document.client_name.as_deref()),
        redirect_uris: RedirectUris(redirect_uris),
        fetched_at: Some(now()),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const ID: &str = "https://app.example/client.json";

    #[test]
    fn only_a_canonical_https_url_with_a_path_is_an_id() {
        let own = "https://notes.example.com";
        assert!(url(ID, own).is_some());
        for invalid in [
            "",
            "0198c5d0-7f0e-7000-8000-000000000000",
            "http://app.example/client",
            "https://app.example",
            "https://app.example/",
            "https://app.example/client?a=1",
            "https://app.example/client?",
            "https://app.example/client#a",
            "https://app.example/client#",
            "https://ana@app.example/client",
            "https://ana:pass@app.example/client",
            "https://@app.example/client",
            "https://app.example:8443/client",
            "https://app.example:443/client",
            "https://app.example./client",
            "https://app.example/a/../client",
            "https://app.example/a/%2e%2E/client",
            "https://app.example/./client",
            "https://App.example/client",
            " https://app.example/client",
            "https://127.0.0.1/client",
            "https://2130706433/client",
            "https://[::1]/client",
            "https://notes.example.com/client",
        ] {
            assert!(url(invalid, own).is_none(), "{invalid}");
        }
    }

    fn parsed(change: impl FnOnce(&mut Value)) -> Option<Client> {
        let mut document = json!({
            "client_id": ID,
            "client_name": "App",
            "redirect_uris": ["https://app.example/callback"],
        });
        change(&mut document);
        parse(ID, document.to_string().as_bytes())
    }

    #[test]
    fn documents_that_need_something_else_are_refused() {
        assert!(parsed(|_| {}).is_some());
        for (name, value) in [
            ("client_id", json!("https://app.example/other.json")),
            ("client_id", json!(null)),
            ("redirect_uris", json!([])),
            ("redirect_uris", json!(["app://callback"])),
            ("token_endpoint_auth_method", json!("private_key_jwt")),
            ("token_endpoint_auth_methods_supported", json!([])),
            ("grant_types", json!(["client_credentials"])),
            ("response_types", json!(["token"])),
        ] {
            let refused = parsed(|document| document[name] = value.clone()).is_none();
            assert!(refused, "{name}: {value}");
        }
        assert!(parse(ID, b"<!doctype html>").is_none());
    }

    #[test]
    fn list_of_methods_counts_more_than_the_single_one() {
        let client = parsed(|document| {
            document["token_endpoint_auth_method"] = json!("private_key_jwt");
            document["token_endpoint_auth_methods_supported"] = json!(["none", "private_key_jwt"]);
        });
        assert!(client.is_some());
        let client = parsed(|document| {
            document["token_endpoint_auth_method"] = json!("none");
            document["token_endpoint_auth_methods_supported"] = json!(["private_key_jwt"]);
        });
        assert!(client.is_none());
    }

    #[test]
    fn only_the_usable_redirect_uris_are_kept() {
        let uris = json!(["app://callback", "https://app.example/callback"]);
        let client = parsed(|document| document["redirect_uris"] = uris);
        let RedirectUris(kept) = client.unwrap().redirect_uris;
        assert_eq!(kept, ["https://app.example/callback"]);
    }
}

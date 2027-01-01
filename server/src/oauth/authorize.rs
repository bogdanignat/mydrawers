//! The request that a client sends through the user's browser.

use serde::{Deserialize, Deserializer};
use url::Url;

use super::{client, redirect_uri};
use crate::{
    AppState,
    auth::scopes::{Access, Scopes},
    config::Module,
    repo::oauth_clients::Client,
    secret::Secret,
};

/// Why the user sees an error page. Never a redirect: the request may come from anyone.
#[derive(Debug)]
pub enum Refusal {
    Because(&'static str),
    Internal(anyhow::Error),
}

impl From<sqlx::Error> for Refusal {
    fn from(error: sqlx::Error) -> Self {
        Self::Internal(error.into())
    }
}

#[derive(Deserialize)]
pub struct Parameters {
    #[serde(default, deserialize_with = "non_empty")]
    response_type: Option<String>,
    #[serde(default, deserialize_with = "non_empty")]
    client_id: Option<String>,
    #[serde(default, deserialize_with = "non_empty")]
    redirect_uri: Option<String>,
    #[serde(default, deserialize_with = "non_empty")]
    code_challenge: Option<String>,
    #[serde(default, deserialize_with = "non_empty")]
    code_challenge_method: Option<String>,
    #[serde(default, deserialize_with = "non_empty")]
    resource: Option<String>,
    #[serde(default, deserialize_with = "non_empty")]
    scope: Option<String>,
    #[serde(default, deserialize_with = "non_empty")]
    state: Option<String>,
}

/// A parameter without a value counts as missing (RFC 6749, section 3.1).
pub fn non_empty<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = String::deserialize(deserializer)?;
    Ok(Some(value).filter(|value| !value.is_empty()))
}

/// A valid request, which still needs the user's approval.
pub struct Authorization {
    pub client: Client,
    /// As the client sent it.
    pub redirect_uri: String,
    pub redirect: Url,
    pub code_challenge: String,
    /// The most that the user can approve, only for enabled modules. Never empty.
    pub wanted: Scopes,
    /// Nothing if the app did not name any known scope: then the user has to choose.
    pub preselected: Scopes,
    state: Option<String>,
}

pub async fn validate(
    state: &AppState,
    user_id: &str,
    parameters: Parameters,
) -> Result<Authorization, Refusal> {
    let refuse = |reason| Err(Refusal::Because(reason));
    if parameters.response_type.as_deref() != Some("code") {
        return refuse("The app asked for a kind of access that is not supported.");
    }
    let challenge = parameters.code_challenge.filter(|challenge| {
        // SHA-256 in base64url has the same form as the app's own secrets.
        parameters.code_challenge_method.as_deref() == Some("S256")
            && Secret::parse(challenge).is_some()
    });
    let Some(code_challenge) = challenge else {
        return refuse("The app did not protect its request (PKCE with S256 is required).");
    };
    if parameters
        .resource
        .is_some_and(|resource| resource != state.config.mcp_url())
    {
        return refuse("The app asked for access to another server (invalid_target).");
    }
    let (Some(client_id), Some(redirect_uri)) = (parameters.client_id, parameters.redirect_uri)
    else {
        return refuse("The app did not say who it is or where to return.");
    };

    let client = client::find(state, user_id, &client_id).await?;
    let known = redirect_uri::is_registered(&client.redirect_uris.0, &redirect_uri);
    let Some(redirect) = redirect_uri::parse(&redirect_uri).filter(|_| known) else {
        return refuse("The app asked to return to an address that does not belong to it.");
    };
    let known = Scopes::parse_known(&parameters.scope.unwrap_or_default());
    let wanted = wanted(&known, &state.config.modules);
    if wanted.is_empty() {
        return refuse("The app asked for access to something that this server does not have.");
    }
    Ok(Authorization {
        client,
        redirect_uri,
        redirect,
        code_challenge,
        wanted,
        preselected: known.common(&wanted),
        state: parameters.state,
    })
}

/// An app that names no scope of this server is offered to read.
fn wanted(known: &Scopes, enabled: &[Module]) -> Scopes {
    match known.is_empty() {
        true => Scopes::to(enabled, Access::Read),
        false => known.common(&Scopes::to(enabled, Access::Write)),
    }
}

impl Authorization {
    /// Where the browser takes the answer: `code` or `error`.
    pub fn answer(&self, issuer: &str, name: &str, value: &str) -> String {
        let mut url = self.redirect.clone();
        let mut query = url.query_pairs_mut();
        query.append_pair(name, value);
        if let Some(state) = &self.state {
            query.append_pair("state", state);
        }
        // Tells the client which server has answered (RFC 9207).
        query.append_pair("iss", issuer);
        drop(query);
        url.into()
    }
}

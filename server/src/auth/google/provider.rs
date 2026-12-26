//! The conversation with Google's servers. Tokens and codes never end up in the returned errors.

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use anyhow::{Context, anyhow, ensure};
use openidconnect::{
    AuthenticationFlow, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet,
    EndpointNotSet, EndpointSet, IssuerUrl, Nonce, PkceCodeChallenge, PkceCodeVerifier,
    RedirectUrl, Scope, TokenResponse,
    core::{CoreAuthPrompt, CoreClient, CoreProviderMetadata, CoreResponseType},
    reqwest::{self, redirect},
};
use tokio::time::Instant;

use crate::{
    auth::input,
    config::{Config, GoogleConfig},
    repo::oauth_states::OauthState,
    secret::Secret,
};

const TIMEOUT: Duration = Duration::from_secs(10);
/// How long to wait after a failed refresh of the metadata.
const RETRY_AFTER: Duration = Duration::from_secs(60);
/// Older metadata may contain keys that Google no longer trusts.
const MAX_METADATA_AGE: Duration = Duration::from_secs(24 * 60 * 60);

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

pub struct Provider {
    config: GoogleConfig,
    redirect_url: String,
    /// Only a cache: it is fetched again after a restart.
    cache: Mutex<Option<Cached>>,
}

struct Connection {
    http: reqwest::Client,
    client: Client,
}

struct Cached {
    connection: Arc<Connection>,
    read_at: Instant,
    refresh_at: Instant,
}

impl Cached {
    fn usable(&self) -> anyhow::Result<Arc<Connection>> {
        ensure!(
            self.read_at.elapsed() < MAX_METADATA_AGE,
            "the provider's metadata is too old"
        );
        Ok(self.connection.clone())
    }
}

/// Who signed in at Google, with a verified email.
pub struct Identity {
    /// Google's permanent id of the account, unlike the email.
    pub sub: String,
    /// Normalized like every email in the database.
    pub email: String,
    pub name: String,
}

impl Provider {
    /// `None` if sign-in with Google is not configured.
    pub fn new(config: &Config) -> Option<Self> {
        Some(Self {
            config: config.google.clone()?,
            redirect_url: format!("{}/auth/google/callback", config.public_url),
            cache: Mutex::default(),
        })
    }

    /// `choose_account` makes Google always show which account is about to be used.
    pub async fn authorize_url(
        &self,
        state: &Secret,
        pkce_verifier: &Secret,
        nonce: &Secret,
        choose_account: bool,
    ) -> anyhow::Result<String> {
        let connection = self.connect().await?;
        let state = CsrfToken::new(state.expose().to_owned());
        let nonce = Nonce::new(nonce.expose().to_owned());
        let verifier = PkceCodeVerifier::new(pkce_verifier.expose().to_owned());
        let mut request = connection
            .client
            .authorize_url(
                AuthenticationFlow::<CoreResponseType>::AuthorizationCode,
                move || state,
                move || nonce,
            )
            .add_scopes(["email", "profile"].map(|scope| Scope::new(scope.to_owned())))
            .set_pkce_challenge(PkceCodeChallenge::from_code_verifier_sha256(&verifier));
        if choose_account {
            request = request.add_prompt(CoreAuthPrompt::SelectAccount);
        }
        let (url, _, _) = request.url();
        Ok(url.into())
    }

    /// Exchanges the code and checks the signature, issuer, audience, expiry and nonce of the
    /// returned ID token.
    pub async fn identify(&self, code: &Secret, started: &OauthState) -> anyhow::Result<Identity> {
        let Connection { http, client } = &*self.connect().await?;
        let tokens = client
            .exchange_code(AuthorizationCode::new(code.expose().to_owned()))?
            .set_pkce_verifier(PkceCodeVerifier::new(started.pkce_verifier.clone()))
            .request_async(http)
            .await
            // Without its source, which can quote the response.
            .map_err(|error| anyhow!("code exchange: {error}"))?;
        let claims = tokens
            .id_token()
            .context("the response has no ID token")?
            .claims(
                &client.id_token_verifier(),
                &Nonce::new(started.nonce.clone()),
            )
            .context("invalid ID token")?;

        ensure!(
            claims.email_verified() == Some(true),
            "the email is not verified"
        );
        let email = claims.email().context("the ID token has no email")?;
        let email = input::email(email).map_err(|_| anyhow!("the email is not supported"))?;
        let name = claims.name().and_then(|names| names.get(None));
        Ok(Identity {
            sub: claims.subject().to_string(),
            name: name
                .and_then(|name| input::name(name).ok())
                .unwrap_or_else(|| email.chars().take(input::MAX_NAME).collect()),
            email,
        })
    }

    async fn connect(&self) -> anyhow::Result<Arc<Connection>> {
        if let Some(cached) = &*self.cache()
            && Instant::now() < cached.refresh_at
        {
            return cached.usable();
        }
        // The lock is not held here: parallel requests at worst fetch the same thing twice.
        let discovered = self.discover().await;
        let now = Instant::now();
        let mut cache = self.cache();
        match (discovered, &mut *cache) {
            (Ok(connection), cache) => {
                let connection = Arc::new(connection);
                *cache = Some(Cached {
                    connection: connection.clone(),
                    read_at: now,
                    refresh_at: now + self.config.metadata_lifetime,
                });
                Ok(connection)
            }
            (Err(error), Some(old)) => {
                tracing::warn!("cannot refresh the metadata of the Google sign-in: {error:#}");
                // Later if a parallel request has just refreshed it.
                old.refresh_at = old.refresh_at.max(now + RETRY_AFTER);
                old.usable()
            }
            (Err(error), None) => Err(error),
        }
    }

    fn cache(&self) -> MutexGuard<'_, Option<Cached>> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn discover(&self) -> anyhow::Result<Connection> {
        let http = reqwest::Client::builder()
            .redirect(redirect::Policy::none())
            .timeout(TIMEOUT)
            .build()?;
        let issuer = IssuerUrl::new(self.config.issuer.clone())?;
        let metadata = CoreProviderMetadata::discover_async(issuer, &http)
            .await
            .context("cannot read the provider's metadata")?;
        let client = CoreClient::from_provider_metadata(
            metadata,
            ClientId::new(self.config.client_id.clone()),
            Some(ClientSecret::new(
                self.config.client_secret.expose().to_owned(),
            )),
        )
        .set_redirect_uri(RedirectUrl::new(self.redirect_url.clone())?);
        Ok(Connection { http, client })
    }
}

//! A provider that checks what Google checks, and an app that is configured to use it.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

use axum::{
    Form, Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, Request, StatusCode, header},
    response::Response,
    routing::{get, post},
};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use mydrawers::{db::now, secret::token_hash};
use openidconnect::{
    JsonWebKeyId, PrivateSigningKey,
    core::{CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256, CoreRsaPrivateSigningKey},
};
use rsa::{
    RsaPrivateKey,
    pkcs1::{EncodeRsaPrivateKey, LineEnding},
    rand_core::OsRng,
};
use serde_json::{Value, json};
use url::Url;

use crate::{
    common::{TestApp, cookie, location},
    discovery::Discovery,
};

pub const GOOGLE: &[(&str, &str)] = &[
    ("GOOGLE_CLIENT_ID", "client-id"),
    ("GOOGLE_CLIENT_SECRET", "client-secret"),
];
const CALLBACK: &str = "http://localhost:8080/auth/google/callback";

static KEY: LazyLock<CoreRsaPrivateSigningKey> = LazyLock::new(|| {
    let key = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
    let pem = key.to_pkcs1_pem(LineEnding::LF).unwrap();
    CoreRsaPrivateSigningKey::from_pem(&pem, Some(JsonWebKeyId::new("key".into()))).unwrap()
});

pub struct Google {
    pub app: TestApp,
    pub discovery: Discovery,
    issuer: String,
    grants: Grants,
}

/// By code: the PKCE challenge and the ID token that the code can be exchanged for.
pub type Grants = Arc<Mutex<HashMap<String, (String, String)>>>;

/// A sign-in that is waiting at Google.
pub struct Started {
    pub url: Url,
    pub browser: String,
}

impl Started {
    pub fn parameter(&self, name: &str) -> String {
        let found = self.url.query_pairs().find(|(key, _)| key == name);
        found.unwrap().1.into_owned()
    }
}

impl Google {
    pub async fn new() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let grants = Grants::default();
        let discovery = Discovery::default();
        let routes = Router::new()
            .route(
                "/.well-known/openid-configuration",
                discovery.route(&issuer),
            )
            .route(
                "/jwks",
                get(Json(json!({ "keys": [KEY.as_verification_key()] }))),
            )
            .route("/token", post(token))
            .with_state(grants.clone());
        tokio::spawn(async { axum::serve(listener, routes).await });

        let mut app = TestApp::with(GOOGLE).await;
        let config = Arc::get_mut(&mut app.state.config).unwrap();
        config.google.as_mut().unwrap().issuer = issuer.clone();
        Self {
            app,
            discovery,
            issuer,
            grants,
        }
    }

    /// Follows a link of the app's own page to Google.
    pub async fn start(&self, path: &str, session: &str) -> Started {
        let request = Request::get(path)
            .header("sec-fetch-site", "same-origin")
            .header(header::COOKIE, session);
        let response = self.app.send(request.body(Body::empty()).unwrap()).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        let url = location(&response).parse().unwrap();
        let browser = cookie(&response);
        Started { url, browser }
    }

    /// Returns the code for an ID token with the usual claims, changed by `change`.
    pub fn approve(&self, started: &Started, change: impl FnOnce(&mut Value)) -> String {
        let mut claims = json!({
            "iss": self.issuer,
            "aud": "client-id",
            "sub": "google-ion",
            "email": "Ion@Example.com",
            "email_verified": true,
            "name": "Ion",
            "nonce": started.parameter("nonce"),
            "iat": now(),
            "exp": now() + 3600,
        });
        change(&mut claims);
        self.issue(started, sign(&claims))
    }

    pub fn issue(&self, started: &Started, id_token: String) -> String {
        let mut grants = self.grants.lock().unwrap();
        let code = format!("code-{}", grants.len());
        let challenge = started.parameter("code_challenge");
        grants.insert(code.clone(), (challenge, id_token));
        code
    }

    /// `cookies` are what the browser sends when it returns.
    pub async fn callback(&self, started: &Started, code: &str, cookies: &str) -> Response {
        let state = started.parameter("state");
        let path = format!("/auth/google/callback?state={state}&code={code}&scope=email");
        self.app.get(&path, cookies).await
    }

    /// The whole way, in one browser.
    pub async fn sign_in(
        &self,
        path: &str,
        session: &str,
        change: impl FnOnce(&mut Value),
    ) -> Response {
        let started = self.start(path, session).await;
        let code = self.approve(&started, change);
        let cookies = format!("{session}; {}", started.browser);
        self.callback(&started, &code, &cookies).await
    }
}

pub fn sign(claims: &Value) -> String {
    let encode = |value: &Value| BASE64_URL_SAFE_NO_PAD.encode(value.to_string());
    let header = json!({ "alg": "RS256", "kid": "key", "typ": "JWT" });
    let message = format!("{}.{}", encode(&header), encode(claims));
    let signature = KEY.sign(&RsaSsaPkcs1V15Sha256, message.as_bytes()).unwrap();
    format!("{message}.{}", BASE64_URL_SAFE_NO_PAD.encode(signature))
}

async fn token(
    State(grants): State<Grants>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let client = format!(
        "Basic {}",
        BASE64_STANDARD.encode("client-id:client-secret")
    );
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(token_hash(&form["code_verifier"]));
    let grant = grants.lock().unwrap().get(&form["code"]).cloned();
    match grant {
        Some((expected, id_token))
            if headers[header::AUTHORIZATION] == client
                && form["redirect_uri"] == CALLBACK
                && challenge == expected =>
        {
            let tokens = json!({
                "access_token": "access-token", "token_type": "Bearer", "id_token": id_token,
            });
            (StatusCode::OK, Json(tokens))
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant" })),
        ),
    }
}

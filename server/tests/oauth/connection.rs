//! An app that a signed-in user connects.

use std::sync::Arc;

use axum::{
    http::{Request, StatusCode, header},
    response::Response,
};
use mydrawers::auth::session;
use serde_json::{Value, from_str, json};
use url::{Url, form_urlencoded::Serializer};

use crate::common::{
    TestApp, form, location,
    mcp::{LEGACY, body, message, post},
    text,
};

pub const DCR: &[(&str, &str)] = &[("MYDRAWERS_OAUTH_DCR", "true")];
pub const ISSUER: &str = "http://localhost:8080";
pub const CALLBACK: &str = "https://app.example/callback?from=mydrawers";
/// The example of RFC 7636.
pub const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
pub const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

pub struct Connection {
    pub app: TestApp,
    /// The cookie of the signed-in user.
    pub session: String,
    pub client_id: String,
}

impl Connection {
    /// Of an app that has registered itself.
    pub async fn new() -> Self {
        Self::with(DCR).await
    }

    pub async fn with(vars: &[(&str, &str)]) -> Self {
        let app = TestApp::with(vars).await;
        let registered = register(
            &app,
            json!({ "client_name": "App", "redirect_uris": [CALLBACK] }),
        );
        let client_id = registered.await.1["client_id"].as_str().unwrap().to_owned();
        Self::of(app, &client_id).await
    }

    pub async fn of(app: TestApp, client_id: &str) -> Self {
        let session = session::create(&app.state.db, &app.user_id, None).await;
        let session = format!("mydrawers_session={}", session.unwrap().unwrap().expose());
        let client_id = client_id.to_owned();
        Self {
            app,
            session,
            client_id,
        }
    }

    /// The address of a valid request with some parameters replaced, or left out if empty.
    pub fn authorize(&self, changes: &[(&str, &str)]) -> String {
        let mut parameters = vec![
            ("response_type", "code"),
            ("client_id", &self.client_id),
            ("redirect_uri", CALLBACK),
            ("code_challenge", CHALLENGE),
            ("code_challenge_method", "S256"),
            ("resource", "http://localhost:8080/mcp"),
            ("scope", "notes:read notes:write offline_access"),
            ("state", "a+b c"),
        ];
        parameters.retain(|(name, _)| !changes.iter().any(|(changed, _)| changed == name));
        parameters.extend(changes.iter().filter(|(_, value)| !value.is_empty()));
        let query = Serializer::new(String::new())
            .extend_pairs(parameters)
            .finish();
        format!("/oauth/authorize?{query}")
    }

    pub async fn show(&self, changes: &[(&str, &str)]) -> Response {
        self.app.get(&self.authorize(changes), &self.session).await
    }

    /// Sends the form of the consent page.
    pub async fn decide(&self, path: &str, fields: &[(&str, &str)]) -> Response {
        let fields = [&[("user_id", self.app.user_id.as_str())], fields].concat();
        let mut request = form(path, &fields);
        let cookie = self.session.parse().unwrap();
        request.headers_mut().insert(header::COOKIE, cookie);
        self.app.send(request).await
    }

    /// Approves a request and returns the code.
    pub async fn code(&self) -> String {
        let fields = [("notes", "write"), ("decision", "allow")];
        let response = self.decide(&self.authorize(&[]), &fields).await;
        parameter(&response, "code").unwrap()
    }

    pub async fn redeem(&self, code: &str, changes: &[(&str, &str)]) -> (StatusCode, Value) {
        let mut fields = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", VERIFIER),
            ("client_id", &self.client_id),
            ("redirect_uri", CALLBACK),
        ];
        fields.retain(|(name, _)| !changes.iter().any(|(changed, _)| changed == name));
        fields.extend(changes.iter().filter(|(_, value)| !value.is_empty()));
        self.token(&fields).await
    }

    pub async fn refresh(&self, token: &str) -> (StatusCode, Value) {
        let fields = [("grant_type", "refresh_token"), ("refresh_token", token)];
        self.token(&fields).await
    }

    pub async fn token(&self, fields: &[(&str, &str)]) -> (StatusCode, Value) {
        let body = Serializer::new(String::new()).extend_pairs(fields).finish();
        let request = Request::post("/oauth/token")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        let response = self.app.send(request.body(body.into()).unwrap()).await;
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let status = response.status();
        (status, from_str(&text(response).await).unwrap())
    }

    /// Returns the access and the refresh token of a new grant.
    pub async fn connect(&self) -> (String, String) {
        let (status, tokens) = self.redeem(&self.code().await, &[]).await;
        assert_eq!(status, StatusCode::OK, "{tokens}");
        pair(&tokens)
    }

    pub async fn tools(&self, token: &str) -> Response {
        let request = post()
            .header(header::HOST, "localhost:8080")
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        let list = message(LEGACY, "tools/list", json!({}));
        self.app.send(request.body(body(&list)).unwrap()).await
    }

    pub async fn is_accepted(&self, token: &str) -> bool {
        match self.tools(token).await.status() {
            StatusCode::OK => true,
            StatusCode::UNAUTHORIZED => false,
            other => panic!("{other}"),
        }
    }

    pub async fn revoke(&self, token: &str, client_id: &str) {
        let fields = [("token", token), ("client_id", client_id)];
        let response = self.app.post("/oauth/revoke", &fields).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(text(response).await, "");
    }

    /// How many grants are not revoked.
    pub async fn grants(&self) -> i64 {
        let grants = "SELECT COUNT(*) FROM oauth_grants WHERE revoked_at IS NULL";
        self.app.number(grants).await
    }
}

pub fn pair(tokens: &Value) -> (String, String) {
    let token = |name: &str| tokens[name].as_str().unwrap().to_owned();
    (token("access_token"), token("refresh_token"))
}

/// A parameter of the address to which the response redirects.
pub fn parameter(response: &Response, name: &str) -> Option<String> {
    let url: Url = location(response).parse().unwrap();
    let found = url.query_pairs().find(|(key, _)| key == name);
    found.map(|(_, value)| value.into_owned())
}

pub async fn register(app: &TestApp, client: Value) -> (StatusCode, Value) {
    let request = Request::post("/oauth/register").header(header::CONTENT_TYPE, "application/json");
    let request = request.body(client.to_string().into()).unwrap();
    let response = app.send(request).await;
    let status = response.status();
    let body = text(response).await;
    (status, from_str(&body).unwrap_or_default())
}

/// Answers every read of a document in the same way, which can be changed later.
pub fn serve(app: &mut TestApp) -> Documents {
    let documents = Documents::default();
    let served = documents.clone();
    app.state.fetch_document = Arc::new(move |url| {
        served.0.lock().unwrap().1.push(url.into());
        let answer = served.0.lock().unwrap().0.clone();
        Box::pin(async move { answer })
    });
    documents
}

type Answer = Result<Vec<u8>, mydrawers::oauth::fetch::FetchError>;

/// The answer, and the addresses that were read.
#[derive(Clone)]
pub struct Documents(Arc<std::sync::Mutex<(Answer, Vec<String>)>>);

impl Default for Documents {
    fn default() -> Self {
        let answer = Err(mydrawers::oauth::fetch::FetchError::Unavailable);
        Self(Arc::new((answer, Vec::new()).into()))
    }
}

impl Documents {
    pub fn answer(&self, answer: Answer) {
        self.0.lock().unwrap().0 = answer;
    }

    pub fn reads(&self) -> Vec<String> {
        self.0.lock().unwrap().1.clone()
    }
}

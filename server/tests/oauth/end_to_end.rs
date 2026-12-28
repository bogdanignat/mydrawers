use axum::http::{StatusCode, header};
use serde_json::{Value, from_str, json};

use crate::{
    common::{
        EMAIL, PASSWORD, TestApp, cookie, location,
        mcp::{body, initialize, post},
        text,
    },
    connection::{CALLBACK, Connection, DCR, ISSUER, pair, parameter, register, serve},
};

/// As published by the two clients.
const CLAUDE: &str = r#"{"client_id":"https://claude.ai/oauth/mcp-oauth-client-metadata","client_name":"Claude","redirect_uris":["https://claude.ai/api/mcp/auth_callback"],"grant_types":["authorization_code","refresh_token","urn:ietf:params:oauth:grant-type:jwt-bearer"],"response_types":["code"],"token_endpoint_auth_method":"none"}"#;
const CHATGPT: &str = r#"{"client_id":"https://chatgpt.com/oauth/client.json","redirect_uris":["https://chatgpt.com/connector_platform_oauth_redirect"],"client_name":"ChatGPT","token_endpoint_auth_method":"private_key_jwt","token_endpoint_auth_methods_supported":["none","private_key_jwt"],"grant_types":["authorization_code","refresh_token","urn:ietf:params:oauth:grant-type:jwt-bearer"],"response_types":["code"],"token_endpoint_auth_signing_alg":"RS256","jwks_uri":"https://chatgpt.com/oauth/jwks.json"}"#;

async fn json_at(app: &TestApp, url: &str) -> Value {
    let path = url.strip_prefix(ISSUER).unwrap();
    let response = app.get(path, "").await;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    from_str(&text(response).await).unwrap()
}

/// From the refusal of `/mcp` to the metadata of the authorization server.
async fn discover(app: &TestApp) -> Value {
    let request = post().header(header::HOST, "localhost:8080");
    let refused = app.send(request.body(body(&initialize())).unwrap()).await;
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    let challenge = refused.headers()[header::WWW_AUTHENTICATE]
        .to_str()
        .unwrap();
    let (_, rest) = challenge.split_once(r#"resource_metadata=""#).unwrap();
    let resource = json_at(app, rest.split('"').next().unwrap()).await;
    assert_eq!(resource["resource"], "http://localhost:8080/mcp");
    assert_eq!(resource["authorization_servers"], json!([ISSUER]));
    let root = format!("{ISSUER}/.well-known/oauth-protected-resource");
    assert_eq!(json_at(app, &root).await, resource);

    let server = format!("{ISSUER}/.well-known/oauth-authorization-server");
    let server = json_at(app, &server).await;
    assert_eq!(server["issuer"], ISSUER);
    server
}

/// Signs in, approves, uses the notes, refreshes and disconnects.
async fn use_from_login_to_revocation(mut connection: Connection, callback: &str) {
    let path = connection.authorize(&[("redirect_uri", callback)]);
    let login = connection.app.get(&path, "").await;
    assert_eq!(login.status(), StatusCode::SEE_OTHER);
    let next = parameter_of_path(location(&login), "next");
    assert_eq!(next, path);
    let fields = [("email", EMAIL), ("password", PASSWORD), ("next", &next)];
    let signed_in = connection.app.post("/login", &fields).await;
    assert_eq!(location(&signed_in), path);
    connection.session = cookie(&signed_in);

    let page = connection.app.get(&path, &connection.session).await;
    assert_eq!(page.status(), StatusCode::OK);
    let approved = connection
        .decide(&path, &[("notes", "write"), ("decision", "allow")])
        .await;
    assert_eq!(approved.status(), StatusCode::SEE_OTHER);
    assert!(location(&approved).starts_with(callback));
    assert_eq!(parameter(&approved, "state").unwrap(), "a+b c");
    assert_eq!(parameter(&approved, "iss").unwrap(), ISSUER);

    let code = parameter(&approved, "code").unwrap();
    let resource = ("resource", "http://localhost:8080/mcp");
    let (status, tokens) = connection
        .redeem(&code, &[("redirect_uri", callback), resource])
        .await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 3600);
    assert_eq!(tokens["scope"], "notes:read notes:write");
    let (access, refresh) = pair(&tokens);
    assert!(access.starts_with("mda_") && refresh.starts_with("mdf_"));

    let tools = text(connection.tools(&access).await).await;
    let tools: Value = from_str(&tools).unwrap();
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 13);

    let (status, tokens) = connection.refresh(&refresh).await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    let (new_access, new_refresh) = pair(&tokens);
    assert!(connection.is_accepted(&new_access).await);
    connection.revoke(&new_refresh, &connection.client_id).await;
    for token in [&access, &new_access] {
        assert!(!connection.is_accepted(token).await);
    }
    let (status, error) = connection.refresh(&new_refresh).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error, json!({ "error": "invalid_grant" }));
}

fn parameter_of_path(path: &str, name: &str) -> String {
    let url = url::Url::parse(ISSUER).unwrap().join(path).unwrap();
    let found = url.query_pairs().find(|(key, _)| key == name);
    found.unwrap().1.into_owned()
}

#[tokio::test]
async fn client_that_registers_itself() {
    let app = TestApp::with(DCR).await;
    let server = discover(&app).await;
    assert_eq!(
        server["registration_endpoint"],
        format!("{ISSUER}/oauth/register")
    );
    let client = json!({
        "client_name": "App",
        "redirect_uris": [CALLBACK],
        "token_endpoint_auth_method": "client_secret_post",
    });
    let (status, registered) = register(&app, client).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(registered["token_endpoint_auth_method"], "none");
    assert!(registered.get("client_secret").is_none());
    let client_id = registered["client_id"].as_str().unwrap();
    let connection = Connection::of(app, client_id).await;
    use_from_login_to_revocation(connection, CALLBACK).await;
}

#[tokio::test]
async fn claude_and_chatgpt_with_their_published_documents() {
    for document in [CLAUDE, CHATGPT] {
        let client: Value = from_str(document).unwrap();
        let client_id = client["client_id"].as_str().unwrap();
        let mut app = TestApp::new().await;
        let documents = serve(&mut app);
        documents.answer(Ok(document.into()));

        let server = discover(&app).await;
        assert_eq!(server["client_id_metadata_document_supported"], true);
        assert_eq!(
            server["token_endpoint_auth_methods_supported"],
            json!(["none"])
        );
        assert_eq!(server["code_challenge_methods_supported"], json!(["S256"]));
        assert_eq!(
            server["authorization_response_iss_parameter_supported"],
            true
        );
        let connection = Connection::of(app, client_id).await;
        let callback = client["redirect_uris"][0].as_str().unwrap();
        // Without a session, nobody can make the server read an address.
        let anonymous = connection.authorize(&[("redirect_uri", callback)]);
        connection.app.get(&anonymous, "").await;
        assert!(documents.reads().is_empty());
        use_from_login_to_revocation(connection, callback).await;
        assert_eq!(documents.reads(), [client_id]);
    }
}

#[tokio::test]
async fn without_the_notes_module_apps_get_only_the_tasks() {
    let connection = Connection::with(&[DCR[0], ("MYDRAWERS_MODULES", "tasks")]).await;
    let server = discover(&connection.app).await;
    let offered = json!(["tasks:read", "tasks:write", "offline_access"]);
    assert_eq!(server["scopes_supported"], offered);

    let refused = connection.show(&[("scope", "notes:read")]).await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let path = connection.authorize(&[("scope", "notes:write tasks:write")]);
    let allow = ("decision", "allow");
    let refused = connection.decide(&path, &[("notes", "read"), allow]).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let approved = connection.decide(&path, &[("tasks", "write"), allow]).await;
    let code = parameter(&approved, "code").unwrap();
    let (_, tokens) = connection.redeem(&code, &[]).await;
    assert_eq!(tokens["scope"], "tasks:read tasks:write");
    assert!(connection.is_accepted(&pair(&tokens).0).await);
}

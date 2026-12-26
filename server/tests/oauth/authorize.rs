//! The page where the user decides, and everything that never gets there.

use axum::http::{StatusCode, header};
use mydrawers::repo::users::{self, Role};
use serde_json::json;

use crate::{
    common::{TestApp, form, location, text},
    connection::{CALLBACK, CHALLENGE, Connection, DCR, ISSUER, VERIFIER, parameter, register},
};

const ALLOW: &[(&str, &str)] = &[("decision", "allow")];

#[tokio::test]
async fn invalid_requests_get_a_page_and_never_a_redirect() {
    let connection = Connection::new().await;
    let plain_challenge = &VERIFIER[..42];
    for change in [
        ("redirect_uri", "https://evil.example/callback"),
        ("redirect_uri", "https://app.example/callback"),
        (
            "redirect_uri",
            "https://app.example:8443/callback?from=mydrawers",
        ),
        ("redirect_uri", ""),
        ("client_id", ""),
        ("client_id", "unknown"),
        ("client_id", "http://app.example/client"),
        ("client_id", "https://localhost/client"),
        ("response_type", ""),
        ("response_type", "token"),
        ("code_challenge", ""),
        ("code_challenge", plain_challenge),
        (
            "code_challenge",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw+cM",
        ),
        ("code_challenge_method", ""),
        ("code_challenge_method", "plain"),
        ("resource", "https://other.example/mcp"),
        ("resource", ISSUER),
    ] {
        let shown = connection.show(&[change]).await;
        let sent = connection
            .decide(&connection.authorize(&[change]), ALLOW)
            .await;
        for response in [shown, sent] {
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{change:?}");
            assert!(!response.headers().contains_key(header::LOCATION));
            let page = text(response).await;
            assert!(page.contains("This app cannot be connected"), "{page}");
        }
    }
    let repeated = format!("{}&state=again", connection.authorize(&[]));
    let response = connection.app.get(&repeated, &connection.session).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        connection
            .app
            .number("SELECT COUNT(*) FROM oauth_grants")
            .await,
        0
    );
}

#[tokio::test]
async fn page_shows_who_asks_for_what() {
    let app = TestApp::with(DCR).await;
    let client = json!({
        "client_name": "Claude <b>\u{202e}",
        "redirect_uris": ["https://app.example:8443/callback"],
    });
    let (_, client) = register(&app, client).await;
    let connection = Connection::of(app, client["client_id"].as_str().unwrap()).await;
    let callback = ("redirect_uri", "https://app.example:8443/callback");
    let response = connection.show(&[callback]).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let page = text(response).await;
    for shown in [
        "Claude &#60;b&#62;”",
        "not verified",
        ">app.example<",
        "ana@example.com",
        r#"name="write" value="1" checked"#,
        "Approve only if you started this connection yourself, just now.",
    ] {
        assert!(page.contains(shown), "{shown}: {page}");
    }
    assert!(!page.contains("runs on your computer"));

    for scope in ["", "notes:read", "notes:delete offline_access"] {
        let page = text(connection.show(&[callback, ("scope", scope)]).await).await;
        assert!(page.contains(r#"name="write" value="1">"#), "{page}");
    }
}

#[tokio::test]
async fn apps_on_the_own_computer_get_a_warning_and_any_port() {
    let app = TestApp::with(DCR).await;
    let uris = json!(["http://localhost/callback", "http://127.0.0.1/callback"]);
    let (_, client) = register(&app, json!({ "redirect_uris": uris })).await;
    let connection = Connection::of(app, client["client_id"].as_str().unwrap()).await;
    let callback = ("redirect_uri", "http://localhost:3118/callback");
    let response = connection.show(&[callback]).await;
    let csp = response.headers()[header::CONTENT_SECURITY_POLICY].to_str();
    assert!(
        csp.unwrap()
            .contains("form-action 'self' http://localhost:3118;")
    );
    assert!(
        text(response)
            .await
            .contains("Any program there can pretend to be it.")
    );

    let approved = connection
        .decide(&connection.authorize(&[callback]), ALLOW)
        .await;
    assert!(location(&approved).starts_with("http://localhost:3118/callback?code="));
}

#[tokio::test]
async fn only_the_consent_page_may_lead_to_the_app() {
    let connection = Connection::new().await;
    let policy = async |changes: &[(&str, &str)]| {
        let response = connection.show(changes).await;
        let policy = response.headers()[header::CONTENT_SECURITY_POLICY].to_str();
        policy.unwrap().to_owned()
    };
    let usual = policy(&[("response_type", "token")]).await;
    assert!(usual.contains("; form-action 'self'; "), "{usual}");
    let consent = policy(&[]).await;
    let target = "form-action 'self' https://app.example;";
    assert_eq!(consent, usual.replace("form-action 'self';", target));
}

#[tokio::test]
async fn denying_tells_the_app_and_gives_nothing() {
    let connection = Connection::new().await;
    let path = connection.authorize(&[]);
    let fields = [("write", "1"), ("decision", "deny")];
    let denied = connection.decide(&path, &fields).await;
    assert_eq!(denied.status(), StatusCode::SEE_OTHER);
    assert!(location(&denied).starts_with(CALLBACK));
    assert_eq!(parameter(&denied, "error").unwrap(), "access_denied");
    assert_eq!(parameter(&denied, "state").unwrap(), "a+b c");
    assert_eq!(parameter(&denied, "iss").unwrap(), ISSUER);
    assert_eq!(parameter(&denied, "code"), None);
    assert_eq!(connection.grants().await, 0);
}

#[tokio::test]
async fn only_the_values_of_the_page_are_accepted() {
    let connection = Connection::new().await;
    let path = connection.authorize(&[]);
    for fields in [
        &[][..],
        &[("decision", "")],
        &[("decision", "ALLOW")],
        &[("decision", "allow"), ("decision", "deny")],
        &[("decision", "allow"), ("write", "")],
        &[("decision", "allow"), ("write", "0")],
        &[("decision", "allow"), ("write", "on")],
        &[("decision", "allow"), ("write", "1"), ("write", "1")],
    ] {
        let refused = connection.decide(&path, fields).await;
        assert_eq!(
            refused.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{fields:?}"
        );
    }
    assert_eq!(connection.grants().await, 0);
}

#[tokio::test]
async fn other_sites_and_other_accounts_cannot_approve() {
    let connection = Connection::new().await;
    let path = connection.authorize(&[]);
    let user_id = connection.app.user_id.as_str();
    let request = |site: &'static str, user_id: &str| {
        let mut request = form(&path, &[("user_id", user_id), ("decision", "allow")]);
        let headers = request.headers_mut();
        headers.insert("sec-fetch-site", site.parse().unwrap());
        headers.insert(header::COOKIE, connection.session.parse().unwrap());
        request
    };
    let forged = connection.app.send(request("cross-site", user_id)).await;
    assert_eq!(forged.status(), StatusCode::FORBIDDEN);

    // The page was shown to someone who was signed in here before.
    let db = &connection.app.state.db;
    let other = users::insert(
        db,
        "ion@example.com",
        "Ion",
        Role::Member,
        Some("hash"),
        None,
    );
    let other = other.await.unwrap();
    let changed = connection.app.send(request("same-origin", &other)).await;
    assert_eq!(changed.status(), StatusCode::CONFLICT);
    let page = text(changed).await;
    assert!(page.contains("another account") && page.contains(user_id));

    let mut anonymous = request("same-origin", user_id);
    anonymous.headers_mut().remove(header::COOKIE);
    let anonymous = connection.app.send(anonymous).await;
    assert_eq!(location(&anonymous), "/login");
    assert_eq!(connection.grants().await, 0);
}

#[tokio::test]
async fn user_can_refuse_writing() {
    let connection = Connection::new().await;
    let approved = connection.decide(&connection.authorize(&[]), ALLOW).await;
    let code = parameter(&approved, "code").unwrap();
    let (_, tokens) = connection.redeem(&code, &[]).await;
    assert_eq!(tokens["scope"], "notes:read");
    let access = tokens["access_token"].as_str().unwrap();
    let tools = text(connection.tools(access).await).await;
    assert!(tools.contains(r#""name":"notes_read""#), "{tools}");
    assert!(!tools.contains(r#""name":"notes_update""#), "{tools}");
}

#[tokio::test]
async fn missing_resource_and_state_are_accepted() {
    let connection = Connection::new().await;
    let path = connection.authorize(&[("resource", ""), ("state", ""), ("scope", "")]);
    let approved = connection.decide(&path, ALLOW).await;
    assert_eq!(parameter(&approved, "state"), None);
    let code = parameter(&approved, "code").unwrap();
    let stored = sqlx::query_scalar::<_, String>("SELECT code_challenge FROM oauth_codes");
    let stored = stored.fetch_one(&connection.app.state.db).await.unwrap();
    assert_eq!(stored, CHALLENGE);
    assert_eq!(connection.redeem(&code, &[]).await.0, StatusCode::OK);
}

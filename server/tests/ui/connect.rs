use axum::http::{StatusCode, header};
use mydrawers::{
    auth::{bearer, scopes::Scope},
    db::now,
};

use crate::{
    common::{HTTPS, TestApp, location, mcp, text},
    site::Site,
};

const READ: &str = "notes:read";
const WRITE: &str = "notes:read notes:write";

fn fields<'a>(name: &'a str, access: &'a str, lifetime: &'a str) -> [(&'a str, &'a str); 3] {
    [("name", name), ("access", access), ("lifetime", lifetime)]
}

/// The token on the page, as the user copies it.
fn token_on(page: &str) -> &str {
    let token = page.split("<code id=\"token\">").nth(1).unwrap();
    token.split('<').next().unwrap()
}

#[tokio::test]
async fn token_is_shown_only_in_the_response_that_creates_it() {
    let site = Site::new().await;
    let created = site
        .post(
            "/connect/tokens",
            &site.member,
            &fields("Laptop", WRITE, "30"),
        )
        .await;
    assert_eq!(created.status(), StatusCode::OK);
    assert_eq!(created.headers()[header::CACHE_CONTROL], "no-store");
    for name in [header::LOCATION, header::SET_COOKIE] {
        assert!(!created.headers().contains_key(name));
    }
    let page = text(created).await;
    let token = token_on(&page);
    assert!(token.starts_with("mdr_"));
    // On its own, and in the texts for Claude Code, Cursor and stdio.
    assert_eq!(page.matches(token).count(), 4);
    assert!(!page.contains("YOUR_TOKEN"));

    let identity = bearer::identify(site.family.db(), token).await.unwrap();
    let identity = identity.unwrap();
    assert_eq!(identity.user.id, site.family.member.user.id);
    assert_eq!(identity.label, "Laptop");
    assert!(identity.scopes.allows(Scope::NotesWrite));

    let page = site.page("/connect", &site.member).await;
    assert!(page.contains("Laptop") && page.contains(&token[..10]) && page.contains("YOUR_TOKEN"));
    assert!(!page.contains(token));
    assert!(
        !site
            .page("/connect", &site.admin)
            .await
            .contains("/revoke\"")
    );
}

#[tokio::test]
async fn token_has_the_chosen_access_and_lifetime() {
    let site = Site::new().await;
    for (access, lifetime, days) in [
        (READ, "30", Some(30)),
        (WRITE, "90", Some(90)),
        (READ, "365", Some(365)),
        (WRITE, "never", None),
    ] {
        let fields = fields("x", access, lifetime);
        let created = site.post("/connect/tokens", &site.member, &fields).await;
        assert_eq!(created.status(), StatusCode::OK);
        let stored = "SELECT scopes, expires_at FROM mcp_tokens ORDER BY id DESC LIMIT 1";
        let stored = sqlx::query_as::<_, (String, Option<i64>)>(stored);
        let (scopes, expires_at) = stored.fetch_one(site.family.db()).await.unwrap();
        assert_eq!(scopes, access);
        let expected = days.map(|days: i64| now() + days * 86400);
        let difference = expires_at.unwrap_or_default() - expected.unwrap_or_default();
        assert_eq!(expires_at.is_some(), expected.is_some());
        assert!((-5..=0).contains(&difference), "{lifetime}");
    }
}

#[tokio::test]
async fn unknown_choices_create_no_token() {
    let site = Site::new().await;
    for fields in [
        fields("", READ, "30"),
        fields("x", "notes:read admin", "30"),
        // Valid as scopes, but not offered.
        fields("x", "", "30"),
        fields("x", "notes:write", "30"),
        fields("x", READ, "31"),
        fields("x", READ, ""),
    ] {
        let refused = site.post("/connect/tokens", &site.member, &fields).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
    let tokens = "SELECT COUNT(*) FROM mcp_tokens";
    assert_eq!(site.family.app.number(tokens).await, 0);
}

#[tokio::test]
async fn session_that_ends_meanwhile_gets_no_token() {
    let site = Site::new().await;
    let app = &site.family.app;
    let fields = fields("Laptop", WRITE, "never");
    let end = "DELETE FROM sessions";
    let refused = app.post_overtaken(&site.member, "/connect/tokens", &fields, end);
    assert_eq!(location(&refused.await), "/login");
    assert_eq!(app.number("SELECT COUNT(*) FROM mcp_tokens").await, 0);
}

#[tokio::test]
async fn only_the_owner_revokes_a_token() {
    let site = Site::new().await;
    let db = site.family.db();
    let token = mcp::token(db, &site.family.member.user.id, READ).await;
    let id: String = sqlx::query_scalar("SELECT id FROM mcp_tokens")
        .fetch_one(db)
        .await
        .unwrap();
    let path = format!("/connect/tokens/{id}/revoke");
    for other in [&site.owner, &site.admin] {
        let refused = site.post(&path, other, &[]).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND);
        assert!(bearer::identify(db, &token).await.unwrap().is_some());
    }
    assert!(site.page("/connect", &site.member).await.contains(&path));
    assert_eq!(site.submit(&path, &site.member, &[]).await, "/connect");
    assert!(bearer::identify(db, &token).await.unwrap().is_none());
    assert!(!site.page("/connect", &site.member).await.contains(&path));
}

#[tokio::test]
async fn local_address_is_explained() {
    const CLOUD: &str = "Claude and ChatGPT run in the cloud and cannot reach it.";
    for address in ["http://localhost:8080", "http://127.0.0.1", "http://[::1]"] {
        let local = TestApp::with(&[("MYDRAWERS_PUBLIC_URL", address)]).await;
        let page = text(local.get("/connect", &local.session().await).await).await;
        assert!(page.contains(&format!("{address}/mcp")) && page.contains(CLOUD));
        assert!(page.contains("MYDRAWERS_PUBLIC_URL"));
    }
    let public = TestApp::with(HTTPS).await;
    let page = text(public.get("/connect", &public.session().await).await).await;
    assert!(page.contains("https://notes.example.com/mcp") && !page.contains(CLOUD));
}

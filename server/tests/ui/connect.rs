use axum::http::{StatusCode, header};
use mydrawers::{auth::bearer, db::now};

use crate::{
    common::{location, mcp, text},
    site::Site,
};

/// The choices for the notes and for the tasks.
type Access = (&'static str, &'static str);
const READ: Access = ("read", "none");
const WRITE: Access = ("write", "none");

fn fields<'a>(name: &'a str, (notes, tasks): Access, lifetime: &'a str) -> [(&'a str, &'a str); 4] {
    [
        ("name", name),
        ("notes", notes),
        ("tasks", tasks),
        ("lifetime", lifetime),
    ]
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
    assert_eq!(identity.scopes.to_string(), "notes:read notes:write");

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
    let everything = "notes:read notes:write tasks:read tasks:write";
    for (access, saved, lifetime, days) in [
        (READ, "notes:read", "30", Some(30)),
        (("none", "read"), "tasks:read", "90", Some(90)),
        (WRITE, "notes:read notes:write", "365", Some(365)),
        (("write", "write"), everything, "never", None),
    ] {
        let fields = fields("x", access, lifetime);
        let created = site.post("/connect/tokens", &site.member, &fields).await;
        assert_eq!(created.status(), StatusCode::OK);
        let stored = "SELECT scopes, expires_at FROM mcp_tokens ORDER BY id DESC LIMIT 1";
        let stored = sqlx::query_as::<_, (String, Option<i64>)>(stored);
        let (scopes, expires_at) = stored.fetch_one(site.family.db()).await.unwrap();
        assert_eq!(scopes, saved);
        let expected = days.map(|days: i64| now() + days * 86400);
        let difference = expires_at.unwrap_or_default() - expected.unwrap_or_default();
        assert_eq!(expires_at.is_some(), expected.is_some());
        assert!((-5..=0).contains(&difference), "{lifetime}");
    }
}

#[tokio::test]
async fn unknown_choices_create_no_token() {
    let site = Site::new().await;
    let twice = |first, second| {
        [
            ("name", "x"),
            ("notes", first),
            ("notes", second),
            ("lifetime", "30"),
        ]
    };
    for fields in [
        fields("", READ, "30"),
        fields("x", ("none", "none"), "30"),
        fields("x", ("admin", "none"), "30"),
        fields("x", ("", "read"), "30"),
        fields("x", READ, "31"),
        fields("x", READ, ""),
        twice("read", "write"),
        twice("write", "read"),
    ] {
        let refused = site.post("/connect/tokens", &site.member, &fields).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
    let tokens = "SELECT COUNT(*) FROM mcp_tokens";
    assert_eq!(site.family.app.number(tokens).await, 0);
}

#[tokio::test]
async fn list_shows_the_access_of_each_token() {
    let site = Site::new().await;
    let member = &site.family.member.user.id;
    for (scopes, shown) in [
        // As the tokens from before there were tasks.
        ("notes:read", "<span>notes: read only</span>"),
        (
            "notes:read tasks:read tasks:write",
            "<span>notes: read only, tasks: read and write</span>",
        ),
    ] {
        let page = site.page("/connect", &site.member).await;
        assert!(!page.contains(shown), "{page}");
        mcp::token(site.family.db(), member, scopes).await;
        let page = site.page("/connect", &site.member).await;
        assert!(page.contains(shown), "{page}");
    }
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
    let token = mcp::token(db, &site.family.member.user.id, "notes:read").await;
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

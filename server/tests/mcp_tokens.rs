mod common;

use common::{EMAIL, TestApp};
use mydrawers::auth::{
    mcp_token::{authenticate, create, create_in_session, list},
    scopes::{Scope, Scopes},
    session,
};
use sha2::{Digest, Sha256};

async fn is_accepted(app: &TestApp, token: &str) -> bool {
    authenticate(&app.state.db, token).await.unwrap().is_some()
}

async fn new_token(app: &TestApp, expires_at: Option<i64>) -> (String, String) {
    let scopes = Scopes::default();
    let created = create(&app.state.db, &app.user_id, "Laptop", &scopes, expires_at).await;
    let (id, token) = created.unwrap();
    (id, token.expose().to_owned())
}

#[tokio::test]
async fn new_token_identifies_its_user_and_is_stored_only_as_a_hash() {
    let app = TestApp::new().await;
    let (id, token) = new_token(&app, None).await;
    assert_eq!(token.len(), "mdr_".len() + 43);

    let accepted = authenticate(&app.state.db, &token).await.unwrap();
    let (user, scopes, name) = accepted.unwrap();
    assert_eq!(name, "Laptop");
    assert_eq!(user.email, EMAIL);
    assert!(scopes.allows(Scope::NotesRead));
    assert!(!scopes.allows(Scope::NotesWrite));

    let tokens = list(&app.state.db, &app.user_id).await.unwrap();
    assert_eq!(tokens.len(), 1);
    assert_eq!((&tokens[0].id, tokens[0].name.as_str()), (&id, "Laptop"));
    assert_eq!(tokens[0].token_prefix, token[..10]);
    assert_eq!(tokens[0].scopes, "notes:read");
    assert!(!format!("{tokens:?}").contains(&token));
    let stored = sqlx::query_scalar::<_, Vec<u8>>("SELECT token_hash FROM mcp_tokens");
    let stored = stored.fetch_one(&app.state.db).await.unwrap();
    assert_eq!(stored, Sha256::digest(&token).to_vec());
    for guess in ["", "mdr_", &token[..46]] {
        assert!(!is_accepted(&app, guess).await);
    }
}

#[tokio::test]
async fn session_that_ends_meanwhile_creates_no_token() {
    let app = TestApp::new().await;
    let db = &app.state.db;
    let scopes = Scopes::default();
    let ask = async |user_id: &str, session: Option<&str>| {
        let created = create_in_session(db, user_id, session, "Laptop", &scopes, None).await;
        created.unwrap().is_some()
    };
    for end in [
        "DELETE FROM sessions",
        "UPDATE sessions SET expires_at = unixepoch()",
        "UPDATE users SET disabled_at = 1",
    ] {
        let session = session::create(db, &app.user_id, None).await;
        let session = session.unwrap().unwrap();
        let session = Some(session.expose());
        assert!(ask(&app.user_id, session).await);
        assert!(!ask("someone else", session).await);
        assert!(!ask(&app.user_id, None).await);
        app.execute("DELETE FROM mcp_tokens").await;
        app.execute(end).await;
        assert!(!ask(&app.user_id, session).await, "{end}");
        assert_eq!(app.number("SELECT COUNT(*) FROM mcp_tokens").await, 0);
    }
}

#[tokio::test]
async fn token_works_even_if_its_use_cannot_be_recorded() {
    let app = TestApp::new().await;
    let (_, token) = new_token(&app, None).await;
    app.execute(
        "CREATE TRIGGER broken BEFORE UPDATE ON mcp_tokens BEGIN
             SELECT RAISE(ABORT, 'broken');
         END",
    )
    .await;
    assert!(is_accepted(&app, &token).await);
    let recorded = "SELECT COUNT(last_used_at) FROM mcp_tokens";
    assert_eq!(app.number(recorded).await, 0);
}

#[test]
fn scopes_default_to_reading_and_reject_unknown_names() {
    assert_eq!(Scopes::parse(""), Some(Scopes::default()));
    let write = Scopes::parse("notes:write").unwrap();
    assert!(write.allows(Scope::NotesRead) && write.allows(Scope::NotesWrite));
    let both = Scopes::parse("notes:read notes:write").unwrap();
    assert_eq!(both.to_string(), "notes:read notes:write");
    for unknown in ["notes:delete", "notes:read admin", "NOTES:READ"] {
        assert_eq!(Scopes::parse(unknown), None);
    }
}

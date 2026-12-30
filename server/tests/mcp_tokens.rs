mod common;

use common::{EMAIL, TestApp};
use mydrawers::{
    auth::{
        credential::Credential,
        mcp_token::{authenticate, create, create_in_session, list},
        scopes::{Access, Scopes},
        session,
    },
    config::Module,
};
use sha2::{Digest, Sha256};

async fn is_accepted(app: &TestApp, token: &str) -> bool {
    authenticate(&app.state.db, token).await.unwrap().is_some()
}

async fn new_token(app: &TestApp, expires_at: Option<i64>) -> (String, String) {
    let scopes = Scopes::parse("notes:read").unwrap();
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
    let accepted = accepted.unwrap();
    assert_eq!(accepted.label, "Laptop");
    assert_eq!(accepted.user.email, EMAIL);
    assert!(accepted.scopes.allows(Module::Notes, Access::Read));
    assert!(!accepted.scopes.allows(Module::Notes, Access::Write));
    assert!(matches!(accepted.credential, Credential::Token(of) if of == id));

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
    let scopes = Scopes::parse("notes:read").unwrap();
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
fn scopes_belong_to_one_module_and_reject_unknown_names() {
    let nothing = Scopes::parse("").unwrap();
    assert!(nothing.is_empty() && nothing.to_string().is_empty());
    let write = Scopes::parse("notes:write").unwrap();
    assert!(
        write.allows(Module::Notes, Access::Read) && write.allows(Module::Notes, Access::Write)
    );
    for scopes in [nothing, write] {
        assert!(!scopes.allows(Module::Tasks, Access::Read));
    }
    let mixed = Scopes::parse("tasks:write notes:read").unwrap();
    assert!(!mixed.allows(Module::Notes, Access::Write));
    assert_eq!(mixed.to_string(), "notes:read tasks:read tasks:write");
    let older = Scopes::parse("notes:write tasks:write").unwrap();
    assert!(!older.allows(Module::Drawers, Access::Read));
    let drawers = Scopes::parse("drawers:write").unwrap();
    assert_eq!(drawers.to_string(), "drawers:read drawers:write");
    for unknown in [
        "notes:delete",
        "notes:none",
        "notes:read admin",
        "NOTES:READ",
    ] {
        assert_eq!(Scopes::parse(unknown), None);
    }
}

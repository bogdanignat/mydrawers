use sqlx::SqliteConnection;

use super::scopes::{Access, Scopes};
use crate::{
    config::Module,
    db::now,
    repo::{mcp_tokens, oauth_grants},
};

/// What an app is connected with, without the token itself: exactly one of the two.
#[derive(Debug, Clone)]
pub enum Credential {
    /// The id of an OAuth grant.
    Grant(String),
    /// The id of a personal token.
    Token(String),
}

impl Credential {
    /// Whether it is of this user, who is active, can still be used and still allows this. For what an app
    /// does after the request in which its token was accepted.
    pub async fn still_allows(
        &self,
        tx: &mut SqliteConnection,
        user_id: &str,
        module: Module,
        access: Access,
    ) -> sqlx::Result<bool> {
        let scopes = match self {
            Self::Grant(id) => oauth_grants::usable_scopes(tx, user_id, id, now()).await?,
            Self::Token(id) => mcp_tokens::usable_scopes(tx, user_id, id, now()).await?,
        };
        let scopes = scopes.and_then(|scopes| Scopes::parse(&scopes));
        Ok(scopes.is_some_and(|scopes| scopes.allows(module, access)))
    }
}

use sqlx::SqliteExecutor;

use crate::{
    auth::scopes::{Access, Scopes},
    config::Module,
    repo::oauth_grants,
};

/// Whether the app is still connected, by this user, who is active, and may read his tasks. The scopes
/// of its tokens never change, so this is all that can be lost after a token was accepted.
pub async fn may_receive(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    grant_id: &str,
    now: i64,
) -> sqlx::Result<bool> {
    let scopes = oauth_grants::usable_scopes(db, user_id, grant_id, now).await?;
    let scopes = scopes.and_then(|scopes| Scopes::parse(&scopes));
    Ok(scopes.is_some_and(|scopes| scopes.allows(Module::Tasks, Access::Read)))
}

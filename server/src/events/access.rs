use sqlx::SqliteExecutor;

use crate::{
    auth::scopes::{Access, Scopes},
    config::Module,
    repo::oauth_grants,
    tasks::inbox::Kind,
};

/// What the app may be told about now: nothing if it is no longer connected by this user, who has to be
/// active, otherwise the kinds of the enabled modules that it may read.
pub async fn allowed_kinds(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    grant_id: &str,
    enabled: &[Module],
    now: i64,
) -> sqlx::Result<Vec<Kind>> {
    let scopes = oauth_grants::usable_scopes(db, user_id, grant_id, now).await?;
    let scopes = scopes.and_then(|scopes| Scopes::parse(&scopes));
    let scopes = scopes.unwrap_or_default();
    let scopes = scopes.common(&Scopes::to(enabled, Access::Write));
    let kinds = Kind::ALL.into_iter();
    Ok(kinds
        .filter(|kind| scopes.allows(kind.module(), Access::Read))
        .collect())
}

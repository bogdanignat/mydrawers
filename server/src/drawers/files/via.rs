use sqlx::SqliteConnection;

use crate::{
    auth::{credential::Credential, scopes::Access, session::is_still},
    config::Module,
};

/// Through what the actor adds a file. It can end while the file is on its way.
#[derive(Clone, Copy)]
pub enum Via<'a> {
    /// The session of the browser, if it has one.
    Browser(Option<&'a str>),
    App(&'a Credential),
}

impl Via<'_> {
    pub async fn is_still_allowed(
        self,
        tx: &mut SqliteConnection,
        user_id: &str,
    ) -> sqlx::Result<bool> {
        match self {
            Self::Browser(session) => is_still(tx, session, user_id).await,
            Self::App(credential) => {
                let (module, access) = (Module::Drawers, Access::Write);
                credential.still_allows(tx, user_id, module, access).await
            }
        }
    }
}

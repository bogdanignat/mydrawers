//! Who makes a request, and which tools his token allows.

use axum::http::request::Parts;
use rmcp::{ErrorData, RoleServer, model::Tool, service::RequestContext};
use sqlx::SqlitePool;

use super::internal_error;
use crate::{
    auth::{
        bearer::{self, Identity},
        scopes::{Scope, Scopes},
    },
    notes::model::{Actor, ActorKind},
    secret::Secret,
};

#[derive(Clone)]
pub struct Caller {
    pub actor: Actor,
    scopes: Scopes,
}

impl Caller {
    /// The only check of scopes. A tool needs the right to write unless it is marked as read-only.
    pub fn may_use(&self, tool: &Tool) -> bool {
        let annotations = tool.annotations.as_ref();
        match annotations.and_then(|annotations| annotations.read_only_hint) {
            Some(true) => self.scopes.allows(Scope::NotesRead),
            _ => self.may_write(),
        }
    }

    pub fn may_write(&self) -> bool {
        self.scopes.allows(Scope::NotesWrite)
    }
}

impl From<Identity> for Caller {
    fn from(identity: Identity) -> Self {
        Self {
            actor: Actor {
                user: identity.user,
                kind: ActorKind::Mcp,
                label: identity.label,
            },
            scopes: identity.scopes,
        }
    }
}

/// Where the token of a request comes from. It is checked for each request, because it can be
/// revoked at any time.
#[derive(Clone)]
pub enum CallerSource {
    /// The headers of the HTTP request.
    HttpRequest,
    /// The same token for all requests.
    Token(Secret),
}

impl CallerSource {
    pub async fn caller(
        &self,
        db: &SqlitePool,
        context: &RequestContext<RoleServer>,
    ) -> Result<Caller, ErrorData> {
        let token = match self {
            Self::HttpRequest => {
                let parts = context.extensions.get::<Parts>();
                parts.and_then(|parts| bearer::token(&parts.headers))
            }
            Self::Token(token) => Some(token.expose()),
        };
        let identity = match token {
            Some(token) => bearer::identify(db, token).await.map_err(internal_error)?,
            None => None,
        };
        let identity = identity.ok_or_else(|| {
            let message = "The access token was revoked or has expired. \
                Ask the user to connect again with a new one.";
            ErrorData::invalid_request(message, None)
        })?;
        Ok(identity.into())
    }
}

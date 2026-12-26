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

/// How a server learns who makes a request.
#[derive(Clone)]
pub enum CallerSource {
    /// From `bearer::require`, which has checked the token of this HTTP request.
    HttpRequest,
    /// The same token for all requests, checked each time because it can be revoked.
    Token(Secret),
}

impl CallerSource {
    pub async fn caller(
        &self,
        db: &SqlitePool,
        context: &RequestContext<RoleServer>,
    ) -> Result<Caller, ErrorData> {
        let identity = match self {
            Self::HttpRequest => {
                let parts = context.extensions.get::<Parts>();
                let identity = parts.and_then(|parts| parts.extensions.get::<Identity>());
                identity
                    .cloned()
                    .ok_or_else(|| internal_error("the HTTP request has no identity"))?
            }
            Self::Token(token) => {
                let identity = bearer::identify(db, token.expose()).await;
                identity.map_err(internal_error)?.ok_or_else(|| {
                    let message = "The access token was revoked or has expired. \
                        Ask the user to connect again with a new one.";
                    ErrorData::invalid_request(message, None)
                })?
            }
        };
        Ok(identity.into())
    }
}

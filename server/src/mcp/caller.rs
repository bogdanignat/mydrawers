//! Who makes a request, and which tools his token allows.

use axum::http::request::Parts;
use rmcp::{ErrorData, RoleServer, model::Tool, service::RequestContext};
use sqlx::SqlitePool;

use super::internal_error;
use crate::{
    auth::{
        bearer::{self, Identity},
        scopes::{Access, Scopes},
    },
    config::Module,
    notes::model::{Actor, ActorKind},
    secret::Secret,
};

#[derive(Clone)]
pub struct Caller {
    pub actor: Actor,
    /// The connected app, unless he uses a personal token.
    pub grant_id: Option<String>,
    scopes: Scopes,
}

impl Caller {
    /// A token keeps its scopes when a module is disabled, but cannot use them.
    fn new(identity: Identity, enabled: &[Module]) -> Self {
        Self {
            actor: Actor {
                user: identity.user,
                kind: ActorKind::Mcp,
                label: identity.label,
            },
            grant_id: identity.grant_id,
            scopes: identity.scopes.common(&Scopes::to(enabled, Access::Write)),
        }
    }

    /// The only check of scopes, for tools and resources.
    pub fn may(&self, module: Module, access: Access) -> bool {
        self.scopes.allows(module, access)
    }

    /// A tool needs the right to write in its module unless it is marked as read-only.
    pub fn may_use(&self, module: Module, tool: &Tool) -> bool {
        let annotations = tool.annotations.as_ref();
        match annotations.and_then(|annotations| annotations.read_only_hint) {
            Some(true) => self.may(module, Access::Read),
            _ => self.may(module, Access::Write),
        }
    }

    /// Tells the model why it was refused, and what the user can do.
    pub fn refusal(&self, module: Module) -> String {
        let module_name = module.as_str();
        match self.may(module, Access::Read) {
            true => format!(
                "This access token can only read {module_name}. To change them, the user has to \
                 connect with a token that allows writing."
            ),
            false => format!(
                "This access token has no access to {module_name}. To use them, the user has to \
                 connect with a token that allows it."
            ),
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
        enabled: &[Module],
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
        Ok(Caller::new(identity, enabled))
    }
}

#[cfg(test)]
mod tests {
    use rmcp::model::JsonObject;

    use super::*;
    use crate::repo::users::{Role, User};

    #[test]
    fn unmarked_tool_needs_the_right_to_write_in_its_enabled_module() {
        let tool = Tool::new("x", "x", JsonObject::new());
        for (scopes, enabled, allowed) in [
            ("notes:write", &Module::ALL[..], true),
            ("notes:read", &Module::ALL, false),
            ("notes:read tasks:write", &Module::ALL, false),
            ("notes:write", &[Module::Tasks], false),
        ] {
            let user = User {
                id: String::new(),
                email: String::new(),
                name: String::new(),
                role: Role::Admin,
            };
            let identity = Identity {
                user,
                scopes: Scopes::parse(scopes).unwrap(),
                label: String::new(),
                grant_id: None,
            };
            let caller = Caller::new(identity, enabled);
            assert_eq!(caller.may_use(Module::Notes, &tool), allowed, "{scopes}");
        }
    }
}

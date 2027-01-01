//! Who makes a request, and which tools his token allows.

use axum::http::request::Parts;
use rmcp::{ErrorData, RoleServer, model::Tool, service::RequestContext};
use sqlx::SqlitePool;

use super::{internal_error, tools::ToolAccess};
use crate::{
    auth::{
        bearer::{self, ConnectedApp, Identity},
        credential::Credential,
        scopes::{Access, Scopes},
    },
    config::Module,
    notes::model::{Actor, ActorKind},
    repo::users::Role,
    secret::Secret,
    tasks::inbox::Kind,
};

#[derive(Clone)]
pub struct Caller {
    pub actor: Actor,
    /// The connected app, unless he uses a personal token.
    pub app: Option<ConnectedApp>,
    /// For what he does after this request.
    pub credential: Credential,
    scopes: Scopes,
    /// He may write in every enabled module.
    writes_everything: bool,
}

impl Caller {
    /// A token keeps its scopes when a module is disabled, but cannot use them.
    fn new(identity: Identity, enabled: &[Module]) -> Self {
        let everything = Scopes::to(enabled, Access::Write);
        let scopes = identity.scopes.common(&everything);
        Self {
            actor: Actor {
                user: identity.user,
                kind: ActorKind::Mcp,
                label: identity.label,
            },
            app: identity.app,
            credential: identity.credential,
            writes_everything: !scopes.is_empty() && scopes == everything,
            scopes,
        }
    }

    /// The only check of scopes, for tools and resources.
    pub fn may(&self, module: Module, access: Access) -> bool {
        self.scopes.allows(module, access)
    }

    /// The items of the inbox that he may read or, with `Access::Write`, confirm.
    pub fn inbox_kinds(&self, access: Access) -> Vec<Kind> {
        let kinds = Kind::ALL.into_iter();
        kinds
            .filter(|kind| self.may(kind.module(), access))
            .collect()
    }

    /// The whole server has the private data of all users in it, more than any scope gives access to.
    fn may_use_server(&self) -> bool {
        self.actor.user.role == Role::Admin && self.writes_everything
    }

    /// The memory, with its skill, is for everyone who has access to something.
    pub fn may_use_memory(&self) -> bool {
        !self.scopes.is_empty()
    }

    /// A tool of a module or of the inbox needs the right to write in it unless it is marked as
    /// read-only.
    pub fn may_use(&self, access: ToolAccess, tool: &Tool) -> bool {
        let annotations = tool.annotations.as_ref();
        let needed = match annotations.and_then(|annotations| annotations.read_only_hint) {
            Some(true) => Access::Read,
            _ => Access::Write,
        };
        match access {
            ToolAccess::Module(module) => self.may(module, needed),
            ToolAccess::Inbox => !self.inbox_kinds(needed).is_empty(),
            ToolAccess::AnyMember => self.may_use_memory(),
            ToolAccess::ServerAdmin => self.may_use_server(),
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
    use rmcp::model::{JsonObject, ToolAnnotations};

    use super::*;
    use crate::repo::users::User;

    fn caller(role: Role, scopes: &str, enabled: &[Module]) -> Caller {
        let user = User {
            id: String::new(),
            email: String::new(),
            name: String::new(),
            role,
        };
        let identity = Identity {
            user,
            scopes: Scopes::parse(scopes).unwrap(),
            label: String::new(),
            credential: Credential::Token(String::new()),
            app: None,
        };
        Caller::new(identity, enabled)
    }

    #[test]
    fn unmarked_tool_needs_the_right_to_write_in_its_enabled_module() {
        let tool = Tool::new("x", "x", JsonObject::new());
        for (scopes, enabled, allowed) in [
            ("notes:write", &Module::ALL[..], true),
            ("notes:read", &Module::ALL, false),
            ("notes:read tasks:write", &Module::ALL, false),
            ("notes:write", &[Module::Tasks], false),
        ] {
            let caller = caller(Role::Admin, scopes, enabled);
            let may_use = caller.may_use(ToolAccess::Module(Module::Notes), &tool);
            assert_eq!(may_use, allowed, "{scopes}");
        }
    }

    #[test]
    fn tool_of_the_inbox_needs_tasks_or_drawers() {
        let write = Tool::new("x", "x", JsonObject::new());
        let read = write
            .clone()
            .with_annotations(ToolAnnotations::new().read_only(true));
        for (scopes, enabled, reads, writes) in [
            ("tasks:read", &Module::ALL[..], true, false),
            ("drawers:read", &Module::ALL, true, false),
            ("tasks:read drawers:write", &Module::ALL, true, true),
            ("drawers:write", &[Module::Drawers], true, true),
            ("drawers:write", &[Module::Tasks], false, false),
            ("notes:write", &Module::ALL, false, false),
        ] {
            let caller = caller(Role::Member, scopes, enabled);
            let may_use = |tool| caller.may_use(ToolAccess::Inbox, tool);
            assert_eq!(
                (may_use(&read), may_use(&write)),
                (reads, writes),
                "{scopes}"
            );
        }
    }

    #[test]
    fn tool_of_any_member_needs_a_token_with_access_to_an_enabled_module() {
        let tool = Tool::new("x", "x", JsonObject::new());
        for (scopes, enabled, allowed) in [
            ("notes:read", &Module::ALL[..], true),
            ("tasks:read", &Module::ALL, true),
            ("notes:write", &Module::ALL, true),
            ("notes:write", &[Module::Tasks], false),
            ("", &Module::ALL, false),
        ] {
            let caller = caller(Role::Member, scopes, enabled);
            let may_use = caller.may_use(ToolAccess::AnyMember, &tool);
            assert_eq!(may_use, allowed, "{scopes}");
        }
    }

    #[test]
    fn tool_of_the_server_needs_an_admin_who_may_write_in_all_enabled_modules() {
        // Marked as read-only, which must not make it available to more users.
        let annotations = ToolAnnotations::new().read_only(true);
        let tool = Tool::new("x", "x", JsonObject::new()).with_annotations(annotations);
        let all = "notes:write tasks:write drawers:write";
        for (role, scopes, enabled, allowed) in [
            (Role::Admin, all, &Module::ALL[..], true),
            (Role::Admin, "tasks:write", &[Module::Tasks], true),
            (Role::Admin, "notes:write", &[Module::Tasks], false),
            (Role::Admin, "notes:write tasks:write", &Module::ALL, false),
            (Role::Admin, "notes:write tasks:read", &Module::ALL, false),
            (Role::Admin, "notes:write", &Module::ALL, false),
            (Role::Admin, "", &Module::ALL, false),
            (Role::Admin, "", &[], false),
            (Role::Member, all, &Module::ALL, false),
        ] {
            let caller = caller(role, scopes, enabled);
            let may_use = caller.may_use(ToolAccess::ServerAdmin, &tool);
            assert_eq!(may_use, allowed, "{role:?} {scopes}");
        }
    }
}

//! The tools. Their descriptions and the comments on input and output fields are sent to the model.

mod backup;
mod change;
mod drawers;
mod failure;
mod find;
mod folders;
mod memory;
mod read;
mod summary;
mod tasks;

use rmcp::handler::server::tool::ToolRouter;

use super::{caller::Caller, server::Server};
use crate::config::Module;
use failure::Failure;

/// Who may use a tool. Checked only in `Caller::may_use`.
#[derive(Debug, Clone, Copy)]
pub enum ToolAccess {
    /// Needs the scopes of this module, which must be enabled.
    Module(Module),
    /// Any token with access to something, even if only to read.
    AnyMember,
    /// Works on the whole server.
    ServerAdmin,
}

impl ToolAccess {
    /// Like `Caller::refusal`, for what `Caller::may_use` does not allow.
    pub fn refusal(self, caller: &Caller) -> String {
        let message = match self {
            Self::Module(module) => return caller.refusal(module),
            Self::AnyMember => {
                "This access token has no access to anything. To use this tool, the user has to \
                 connect with a token that allows reading or writing."
            }
            Self::ServerAdmin => {
                "Only an admin can use this tool, with an access token that allows writing in all \
                 modules. If the user is an admin, he has to connect with such a token."
            }
        };
        message.to_owned()
    }
}

/// Every tool is here, under the access it needs.
pub fn by_module() -> [(ToolAccess, ToolRouter<Server>); 5] {
    let notes = Server::folder_tools()
        + Server::find_tools()
        + Server::read_tools()
        + Server::change_tools();
    [
        (ToolAccess::Module(Module::Notes), notes),
        (ToolAccess::Module(Module::Tasks), tasks::tools()),
        (ToolAccess::Module(Module::Drawers), drawers::tools()),
        (ToolAccess::AnyMember, Server::memory_tools()),
        (ToolAccess::ServerAdmin, Server::backup_tools()),
    ]
}

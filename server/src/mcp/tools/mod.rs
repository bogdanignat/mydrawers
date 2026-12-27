//! The tools. Their descriptions and the comments on input and output fields are sent to the model.

mod backup;
mod change;
mod failure;
mod find;
mod folders;
mod read;
mod summary;
mod tasks;

use rmcp::handler::server::tool::ToolRouter;

use super::server::Server;
use crate::config::Module;
use failure::Failure;

/// Every tool is here under its module, whose scopes it needs, or under `None` if it works on the whole
/// server.
pub fn by_module() -> [(Option<Module>, ToolRouter<Server>); 3] {
    let notes = Server::folder_tools()
        + Server::find_tools()
        + Server::read_tools()
        + Server::change_tools();
    [
        (Some(Module::Notes), notes),
        (Some(Module::Tasks), tasks::tools()),
        (None, Server::backup_tools()),
    ]
}

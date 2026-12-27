//! The tools. Their descriptions and the comments on input and output fields are sent to the model.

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

/// Every tool is here under its module, whose scopes it needs.
pub fn by_module() -> [(Module, ToolRouter<Server>); 2] {
    let notes = Server::folder_tools()
        + Server::find_tools()
        + Server::read_tools()
        + Server::change_tools();
    [(Module::Notes, notes), (Module::Tasks, tasks::tools())]
}

//! The tools of the tasks module.

mod agenda;
mod change;
mod create;
mod find;
mod inbox;
mod lists;
mod occurrences;
mod people;
mod reminder;
mod repeat;
mod status;
mod summary;

use rmcp::handler::server::tool::ToolRouter;

use crate::mcp::server::Server;

pub fn tools() -> ToolRouter<Server> {
    Server::people_tools()
        + Server::list_tools()
        + Server::agenda_tools()
        + Server::task_find_tools()
        + Server::task_create_tools()
        + Server::task_change_tools()
        + Server::task_status_tools()
        + Server::occurrence_tools()
        + Server::inbox_tools()
}

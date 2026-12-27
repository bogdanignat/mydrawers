//! The tools. Their descriptions and the comments on input and output fields are sent to the model.

mod change;
mod find;
mod folders;
mod read;
mod summary;

use rmcp::{
    ErrorData,
    handler::server::tool::{IntoCallToolResult, ToolRouter},
    model::{CallToolResponse, CallToolResult, ContentBlock},
};

use super::server::Server;
use crate::{config::Module, notes::Error};

/// Every tool is here under its module, whose scopes it needs.
pub fn by_module() -> [(Module, ToolRouter<Server>); 1] {
    let notes = Server::folder_tools()
        + Server::find_tools()
        + Server::read_tools()
        + Server::change_tools();
    [(Module::Notes, notes)]
}

/// An error that the model sees and can act on.
struct Failure(Error);

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self(error)
    }
}

impl IntoCallToolResult for Failure {
    fn into_call_tool_result(self) -> Result<CallToolResponse, ErrorData> {
        let Self(error) = self;
        let advice = match &error {
            Error::NotFound => {
                " Use notes_search, notes_list or folders_list to find the right id."
            }
            Error::Forbidden => {
                " Only the owner of a note, or an admin if the note is shared, can move it to the \
                 trash."
            }
            Error::Conflict { .. } => " Read the note again before updating.",
            Error::TextNotFound => " Read the note again and copy old_text exactly as it is there.",
            Error::TextNotUnique => " Add more of the text around it to old_text.",
            Error::Invalid(_) => "",
            Error::Internal(details) => {
                tracing::error!("MCP tool failed: {details:#}");
                ""
            }
        };
        let message = ContentBlock::text(format!("{error}{advice}"));
        Ok(CallToolResult::error(vec![message]).into())
    }
}

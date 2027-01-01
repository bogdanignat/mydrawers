//! The modules as an MCP server, over HTTP and over stdio.

mod caller;
mod chart_view;
mod events;
pub mod http;
mod instructions;
mod note_view;
mod resources;
mod server;
mod skill;
pub mod stdio;
mod tools;

use rmcp::ErrorData;

/// Details go only to the log.
fn internal_error(error: impl std::fmt::Display) -> ErrorData {
    tracing::error!("MCP request failed: {error:#}");
    ErrorData::internal_error("Something went wrong. Please try again.", None)
}

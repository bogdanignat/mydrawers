use rmcp::{
    Json,
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::Serialize;

use super::summary::iso_date;
use crate::{
    backup,
    mcp::{internal_error, server::Server},
};

/// Never the path or the content: the copy has the private data of all users in it.
#[derive(Serialize, JsonSchema)]
#[schemars(description = "The saved copy.")]
struct SavedCopy {
    file_name: String,
    size_bytes: u64,
    /// As an ISO 8601 date in UTC.
    created_at: String,
}

#[tool_router(router = backup_tools, vis = "pub(super)")]
impl Server {
    /// Save a copy of the whole database, with the data of all users, on the server. Use it only when
    /// the user asks for a backup. The copy stays on the server, on the same disk as the database:
    /// tell the user that it does not replace a copy kept somewhere else. Only the newest 10 are kept:
    /// after that, each new copy deletes the oldest one for good.
    #[tool(
        title = "Back up the database",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn backup_create(&self) -> Result<Json<SavedCopy>, String> {
        let saved = backup::create(&self.db).await;
        let saved = saved.map_err(|error| internal_error(error).message.into_owned())?;
        let saved = saved.ok_or("A copy is being made right now. Try again in a minute.")?;
        Ok(Json(SavedCopy {
            file_name: saved.file_name,
            size_bytes: saved.size_bytes,
            created_at: iso_date(saved.created_at),
        }))
    }
}

use rmcp::{
    Json,
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::Serialize;

use crate::{
    drawers::members,
    mcp::{
        server::Server,
        tools::{Failure, summary::Person},
    },
};

#[derive(Serialize, JsonSchema)]
struct People {
    people: Vec<Person>,
}

#[tool_router(router = drawer_people_tools, vis = "pub(super)")]
impl Server {
    /// List the active members of this server, the user included. Use the ids as member_ids in
    /// drawers_update, to share a drawer only with the members that the user has named.
    #[tool(
        title = "List the people to share a drawer with",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn drawer_people_list(&self) -> Result<Json<People>, Failure> {
        let people = members::people(&self.db).await?;
        let people = people.into_iter().map(Person::from).collect();
        Ok(Json(People { people }))
    }
}

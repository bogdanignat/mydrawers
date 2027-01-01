use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use crate::{
    actor::name_without_email,
    mcp::{
        caller::Caller,
        server::Server,
        tools::{Failure, summary::Person},
    },
    tasks::{model, people},
};

#[derive(Serialize, JsonSchema)]
struct Members {
    members: Vec<Person>,
}

#[derive(Serialize, JsonSchema)]
struct Profile {
    /// Send it as assigned_to for tasks that the user takes care of.
    id: String,
    name: String,
    /// IANA name. Missing if the user has not set one.
    #[serde(skip_serializing_if = "Option::is_none")]
    timezone: Option<String>,
}

impl From<model::Profile> for Profile {
    fn from(profile: model::Profile) -> Self {
        Self {
            id: profile.id,
            name: name_without_email(&profile.name),
            timezone: profile.timezone,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateProfile {
    /// IANA name, such as Europe/Bucharest.
    timezone: String,
}

#[tool_router(router = people_tools, vis = "pub(super)")]
impl Server {
    /// List the members, the user included. A shared list is shared with all of them. Use the ids to
    /// assign tasks.
    #[tool(
        title = "List members",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn members_list(&self) -> Result<Json<Members>, Failure> {
        let members = people::members(&self.db).await?;
        let members = members.into_iter().map(Person::from).collect();
        Ok(Json(Members { members }))
    }

    /// Read the user's id, name and time zone.
    #[tool(
        title = "Read the profile",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn profile_read(
        &self,
        Extension(caller): Extension<Caller>,
    ) -> Result<Json<Profile>, Failure> {
        let profile = people::profile(&self.db, &caller.actor).await?;
        Ok(Json(profile.into()))
    }

    /// Set the user's time zone, in which the times of tasks are given from now on. Ask the user, do
    /// not guess. Tasks that already have a time do not move.
    #[tool(
        title = "Set the time zone",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn profile_update(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<UpdateProfile>,
    ) -> Result<Json<Profile>, Failure> {
        let profile = people::set_timezone(&self.db, &caller.actor, &input.timezone).await?;
        Ok(Json(profile.into()))
    }
}

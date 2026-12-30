use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::summary::{Deleted, DrawerSummary, schema};
use crate::{
    drawers::{
        Error, files,
        model::{DrawerUpdate, ViewSpec},
        service,
    },
    mcp::{
        caller::Caller,
        server::Server,
        tools::{Failure, summary::Visibility},
    },
};

#[derive(Serialize, JsonSchema)]
struct Drawers {
    drawers: Vec<DrawerSummary>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DrawerId {
    /// Id from drawers_list.
    drawer_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateDrawer {
    /// On one line.
    #[schemars(length(min = 1, max = 60))]
    name: String,
    /// `shared` only if the user asked for it: all members can then see the drawer and change its
    /// items. Defaults to `private`: only the user, until he chooses members with drawers_update.
    #[serde(default)]
    visibility: Visibility,
    #[schemars(with = "schema::ViewSpec")]
    view_spec: ViewSpec,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateDrawer {
    drawer_id: String,
    /// The version you have read. The update is refused if the drawer was changed since then.
    expected_version: i64,
    #[schemars(length(min = 1, max = 60))]
    name: Option<String>,
    /// Only when the user explicitly asks for it. `shared` means ALL members: they see all items,
    /// the old ones too, and can change them; it also empties member_ids. `private` means its owner
    /// and the members in member_ids.
    visibility: Option<Visibility>,
    /// Only when the user explicitly asks for it, and only with the members he named: they see all
    /// items of this private drawer and can change them. Ids from drawer_people_list, without the
    /// owner. Replaces the whole list, so send also those who stay; an empty one removes them all.
    #[schemars(length(max = 50))]
    member_ids: Option<Vec<String>>,
    /// Replaces the whole view_spec: send also the parts that stay the same. The values of a field
    /// that is left out are hidden, and come back with it.
    #[schemars(with = "Option<schema::ViewSpec>")]
    view_spec: Option<ViewSpec>,
}

#[derive(Serialize, JsonSchema)]
struct Updated {
    id: String,
    version: i64,
}

#[tool_router(router = drawer_tools, vis = "pub(super)")]
impl Server {
    /// List the user's drawers and the ones that other members share with him, the oldest first.
    #[tool(
        title = "List drawers",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn drawers_list(
        &self,
        Extension(caller): Extension<Caller>,
    ) -> Result<Json<Drawers>, Failure> {
        let actor = &caller.actor;
        let drawers = service::list(&self.db, actor).await?.into_iter();
        let drawers = drawers.map(|drawer| DrawerSummary::new(&self.public_url, actor, drawer));
        Ok(Json(Drawers {
            drawers: drawers.collect(),
        }))
    }

    /// Read a drawer: its fields, its layout and how many items it has. For the items, use
    /// drawer_items_list.
    #[tool(
        title = "Read a drawer",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn drawers_read(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<DrawerId>,
    ) -> Result<Json<DrawerSummary>, Failure> {
        let actor = &caller.actor;
        let drawer = service::read(&self.db, actor, &input.drawer_id).await?;
        Ok(Json(DrawerSummary::new(&self.public_url, actor, drawer)))
    }

    /// Create a drawer for a collection of similar things. Call drawers_list first, to reuse a
    /// drawer that already exists. Then add the things with drawer_items_create.
    #[tool(
        title = "Create a drawer",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn drawers_create(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<CreateDrawer>,
    ) -> Result<Json<DrawerSummary>, Failure> {
        let (actor, visibility) = (&caller.actor, input.visibility.into());
        let created =
            service::create(&self.db, actor, &input.name, visibility, input.view_spec).await?;
        Ok(Json(DrawerSummary::new(&self.public_url, actor, created)))
    }

    /// Rename a drawer, change its fields or its layout, share it with some members or with all of
    /// them, or make it private again. What you leave out stays as it is.
    #[tool(
        title = "Update a drawer",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn drawers_update(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<UpdateDrawer>,
    ) -> Result<Json<Updated>, Failure> {
        let same_look = input.name.is_none() && input.view_spec.is_none();
        if same_look && input.visibility.is_none() && input.member_ids.is_none() {
            let message = "There is nothing to change: send a name, a visibility, member_ids or a \
                           view_spec.";
            return Err(Error::Invalid(message.to_owned()).into());
        }
        let update = DrawerUpdate {
            name: input.name,
            visibility: input.visibility.map(Into::into),
            view_spec: input.view_spec,
            member_ids: input.member_ids,
        };
        let (id, version) = (input.drawer_id, input.expected_version);
        let version = service::update(&self.db, &caller.actor, &id, version, update).await?;
        Ok(Json(Updated { id, version }))
    }

    /// Delete a drawer for good, with all its items and their files: there is no trash. Only when
    /// the user explicitly asks for it.
    #[tool(
        title = "Delete a drawer",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn drawers_delete(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<DrawerId>,
    ) -> Result<Json<Deleted>, Failure> {
        let id = input.drawer_id;
        service::delete(&self.db, &caller.actor, &id).await?;
        files::sweep_briefly(&self.db, self.storage.as_ref()).await;
        Ok(Json(Deleted { id, deleted: true }))
    }
}

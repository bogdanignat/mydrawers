use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use crate::{
    drawers::{Error, files::links},
    mcp::{
        caller::Caller,
        server::Server,
        tools::{Failure, summary::iso_date},
    },
    storage::Storage,
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewLink {
    drawer_id: String,
    /// Id from drawer_items_list or drawer_items_create.
    item_id: String,
    /// The name of the file, with its extension.
    #[schemars(length(min = 1, max = 255))]
    name: String,
    /// The exact size of the file, at most 25 MB.
    #[schemars(range(min = 1, max = 26_214_400))]
    size_bytes: i64,
}

#[derive(Serialize, JsonSchema)]
struct CreatedLink {
    /// Where to send the content of the file, as the body of a PUT request.
    url: String,
    /// The value of the Authorization header of that request. It is a secret: never put it in the url,
    /// and do not show it to the user.
    authorization: String,
    /// As an ISO 8601 date in UTC.
    expires_at: String,
    /// An example. Before it, set the environment variables UPLOAD_AUTHORIZATION, to authorization, and
    /// UPLOAD_FILE, to the path of the file.
    curl: String,
}

#[tool_router(router = drawer_file_tools, vis = "pub(super)")]
impl Server {
    /// Get a link with which you can add one file, such as a PDF or a picture, to an item. Use it only if
    /// you can run a command or send an HTTP request yourself: send the file to the link with PUT, never
    /// through a tool. Otherwise give the user the `web_url` of the item, where he can upload it himself.
    /// It works once, for 10 minutes, and only for a file of exactly this size. If the answer says that the
    /// link was not used, wait a few seconds and try the same one again; after any other failure, ask for
    /// another one. After the upload, read the item with drawer_items_read to confirm that the file is
    /// there.
    #[tool(
        title = "Get a link to upload a file",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn drawer_files_upload_link(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<NewLink>,
    ) -> Result<Json<CreatedLink>, Failure> {
        self.file_storage()?;
        let (token, expires_at) = links::create(
            &self.db,
            &caller.actor,
            &caller.credential,
            &input.drawer_id,
            &input.item_id,
            &input.name,
            input.size_bytes,
        )
        .await?;
        let url = format!("{}/uploads", self.public_url);
        Ok(Json(CreatedLink {
            curl: format!(
                "curl --fail-with-body --header \"Authorization: $UPLOAD_AUTHORIZATION\" \
                 --upload-file \"$UPLOAD_FILE\" \"{url}\""
            ),
            url,
            authorization: format!("Bearer {}", token.expose()),
            expires_at: iso_date(expires_at),
        }))
    }
}

impl Server {
    /// Refused if the server has none.
    pub(super) fn file_storage(&self) -> Result<&Storage, Error> {
        let message = "This server has no storage for files, so no file can be added to an item.";
        let storage = self.storage.as_ref();
        storage.ok_or_else(|| Error::Invalid(message.to_owned()))
    }
}

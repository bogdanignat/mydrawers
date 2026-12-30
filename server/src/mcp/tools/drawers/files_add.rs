//! Adds a file from a chat with ChatGPT, which gives a link to the file instead of its content.

use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    model::MetaObject,
    schemars::{self, JsonSchema, Schema, SchemaGenerator, json_schema},
    tool, tool_router,
};
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::{Value, from_value, json};

use super::{ItemId, summary::item_url};
use crate::{
    drawers::{
        Error, FileError,
        files::{self, NewFile, Via},
    },
    mcp::{caller::Caller, server::Server, tools::Failure},
    outbound::download::{self, DownloadError},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FileToAdd {
    drawer_id: String,
    /// Id from drawer_items_list or drawer_items_create.
    item_id: String,
    /// The file that the user has attached in the chat. The app fills it in: never write it yourself.
    #[serde(deserialize_with = "chat_file")]
    #[schemars(schema_with = "chat_file_schema")]
    file: ChatFile,
}

/// What ChatGPT sends may have more than this, now or later.
#[derive(Deserialize)]
struct ChatFile {
    download_url: String,
    mime_type: Option<String>,
    file_name: Option<String>,
}

impl ChatFile {
    fn name(&self) -> &str {
        match self.file_name.as_deref() {
            Some(name) if !name.trim().is_empty() => name,
            _ => match self.mime_type.as_deref() {
                Some("application/pdf") => "file.pdf",
                Some("image/jpeg") => "file.jpg",
                Some("image/png") => "file.png",
                Some("image/webp") => "file.webp",
                Some("image/gif") => "file.gif",
                _ => "file",
            },
        }
    }
}

/// The error of serde would repeat the value, which can be the link itself.
fn chat_file<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ChatFile, D::Error> {
    let file = from_value(Value::deserialize(deserializer)?);
    file.map_err(|_| D::Error::custom("`file` must be a file attached by the user in the chat"))
}

/// ChatGPT refuses the tool if these four are not declared exactly so.
fn chat_file_schema(_: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "type": "object",
        "properties": {
            "download_url": { "type": "string" },
            "file_id": { "type": "string" },
            "mime_type": { "type": "string" },
            "file_name": { "type": "string" },
        },
        "required": ["download_url", "file_id"],
    })
}

/// Tells ChatGPT in which fields to put an attached file.
fn meta() -> MetaObject {
    let fields = ("openai/fileParams".to_owned(), json!(["file"]));
    MetaObject([fields].into_iter().collect())
}

#[derive(Serialize, JsonSchema)]
struct AddedFile {
    id: String,
    name: String,
    size_bytes: i64,
    /// The page of the item in the web app, where the user finds the file.
    web_url: String,
}

#[tool_router(router = drawer_file_add_tools, vis = "pub(super)")]
impl Server {
    /// Add a file that the user has attached in this chat, such as a PDF or a picture, to an item. It
    /// works only in an app that fills in `file` by itself, such as ChatGPT: never invent or copy a
    /// `download_url`. In any other app use drawer_files_upload_link, or give the user the `web_url` of
    /// the item, where he can upload the file himself. The same call made twice adds the file twice: if
    /// you do not know whether it worked, look at the files with drawer_items_read before you repeat it.
    #[tool(
        title = "Add a file from the chat",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        ),
        meta = meta()
    )]
    async fn drawer_files_add(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<FileToAdd>,
    ) -> Result<Json<AddedFile>, Failure> {
        let storage = self.file_storage()?;
        let url = download::accepted(&input.file.download_url).ok_or_else(|| {
            invalid(
                "This is not a link to a file attached in a chat with ChatGPT. Use \
                 drawer_files_upload_link, or give the user the `web_url` of the item, where he can \
                 upload the file himself.",
            )
        })?;
        let (drawer_id, item_id) = (input.drawer_id, input.item_id);
        let place = ItemId { drawer_id, item_id };
        let (_, item) = self.drawer_item(&caller.actor, &place).await?;
        // Until the file is stored, because it is in memory.
        let _slot = self.downloads.slots.try_acquire().map_err(|_| {
            invalid(
                "The server is receiving too many files right now. Nothing was added: try again in a \
                 few seconds.",
            )
        })?;
        let content = (self.downloads.download)(url).await.map_err(explain)?;
        if content.is_empty() {
            return Err(invalid("The file is empty, so it was not added.").into());
        }
        // The user may have lost his rights during the download: `upload` checks everything again.
        let added = files::upload(
            &self.db,
            storage,
            &caller.actor,
            Via::App(&caller.credential),
            &item.drawer_id,
            &item.id,
            NewFile::new(input.file.name(), content),
        );
        let added = added.await?;
        Ok(Json(AddedFile {
            id: added.id,
            name: added.name,
            size_bytes: added.size_bytes,
            web_url: item_url(&self.public_url, &item),
        }))
    }
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.to_owned())
}

fn explain(error: DownloadError) -> FileError {
    let message = match error {
        DownloadError::TooLarge => return FileError::TooLarge,
        DownloadError::Unavailable => {
            "The file could not be downloaded now. Nothing was added: try again in a few seconds."
        }
        DownloadError::Refused => {
            "The link to the file does not work, maybe because it has expired. Nothing was added: ask \
             the user to attach the file again."
        }
    };
    invalid(message).into()
}

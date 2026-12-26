//! The MCP App that shows a note in the chat: a page that the client opens in a sandboxed frame and
//! gives the result of `notes_read`.

use askama::Template;
use rmcp::{
    model::{ExtensionCapabilities, JsonObject, MetaObject, Resource, ResourceContents},
    serde_json::{self, Value, json},
};
use serde::Serialize;
use tokio::task::spawn_blocking;

use crate::markdown;

/// Clients cache the page by its address: a change that does not fit the old results needs a new one.
pub const URI: &str = "ui://mydrawers/note-view/v1";
const MIME_TYPE: &str = "text/html;profile=mcp-app";
/// The same key is in `note-view.js`.
const RESULT_KEY: &str = "mydrawers/note-view";
/// Longer notes are shown as text, which the result has anyway.
const MAX_HTML: usize = 128 * 1024;

#[derive(Template)]
#[template(path = "../mcp-apps/note-view.html")]
struct Page;

pub fn extension() -> ExtensionCapabilities {
    let settings = object("mimeTypes", json!([MIME_TYPE]));
    ExtensionCapabilities::from([("io.modelcontextprotocol/ui".to_owned(), settings)])
}

/// Tells the client which page shows the results of the tool.
pub fn tool_meta() -> MetaObject {
    MetaObject(object("ui", json!({ "resourceUri": URI })))
}

pub fn resource() -> Resource {
    Resource::new(URI, "note-view")
        .with_title("Note view")
        .with_description("The page that shows a note in the chat")
        .with_mime_type(MIME_TYPE)
        .with_meta(page_meta())
}

pub fn page() -> askama::Result<ResourceContents> {
    let page = ResourceContents::text(Page.render()?, URI);
    Ok(page.with_mime_type(MIME_TYPE).with_meta(page_meta()))
}

fn page_meta() -> MetaObject {
    MetaObject(object("ui", json!({ "prefersBorder": true })))
}

/// What the page needs from a result: the description of the note and its text as safe HTML.
/// Clients do not give it to the model.
pub async fn result_meta(
    note: &(impl Serialize + Sync),
    text: String,
) -> anyhow::Result<Option<MetaObject>> {
    // A long text would keep the other requests of this thread waiting.
    let html = spawn_blocking(move || markdown::render(&text).to_string()).await?;
    if html.len() > MAX_HTML {
        return Ok(None);
    }
    let mut view = serde_json::to_value(note)?;
    view["html"] = html.into();
    Ok(Some(MetaObject(object(RESULT_KEY, view))))
}

fn object(key: &str, value: Value) -> JsonObject {
    JsonObject::from_iter([(key.to_owned(), value)])
}

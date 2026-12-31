//! The MCP App that shows the charts of a drawer in the chat: a page that the client opens in a
//! sandboxed frame and gives the result of `drawer_charts_read`.

use askama::Template;
use rmcp::{
    model::{JsonObject, MetaObject, Resource, ResourceContents},
    serde_json::{self, Value, json},
};
use serde::Serialize;

/// Clients cache the page by its address: a change that does not fit the old results needs a new one.
pub const URI: &str = "ui://mydrawers/chart-view/v1";
const MIME_TYPE: &str = "text/html;profile=mcp-app";
/// The same key is in `ui/mcp-apps/chart-view.js`.
const RESULT_KEY: &str = "mydrawers/chart-view";
/// Without larger ones, the page shows the summary, which the result has anyway.
const MAX_META: usize = 128 * 1024;

#[derive(Template)]
#[template(path = "../mcp-apps/chart-view.html")]
struct Page;

/// Tells the client which page shows the results of the tool.
pub fn tool_meta() -> MetaObject {
    MetaObject(object("ui", json!({ "resourceUri": URI })))
}

pub fn resource() -> Resource {
    Resource::new(URI, "chart-view")
        .with_title("Chart view")
        .with_description("The page that shows the charts of a drawer in the chat")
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

#[derive(Serialize)]
struct View<'a, F> {
    drawer_name: &'a str,
    web_url: &'a str,
    figures: &'a [F],
}

/// All that the page draws. Clients do not give it to the model. None without figures, or if they are
/// too large.
pub fn result_meta(
    drawer_name: &str,
    web_url: &str,
    figures: &[impl Serialize],
) -> serde_json::Result<Option<MetaObject>> {
    let view = serde_json::to_value(View {
        drawer_name,
        web_url,
        figures,
    })?;
    let fits = !figures.is_empty() && view.to_string().len() <= MAX_META;
    Ok(fits.then(|| MetaObject(object(RESULT_KEY, view))))
}

fn object(key: &str, value: Value) -> JsonObject {
    JsonObject::from_iter([(key.to_owned(), value)])
}

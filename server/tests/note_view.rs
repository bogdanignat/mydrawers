//! The MCP App that shows a note in the chat, as a client gets it over HTTP.

mod common;

use common::{
    family::Family,
    mcp::{Client, initialize, message},
};
use mydrawers::notes::model::Visibility::{Private, Shared};
use rmcp::serde_json::{Value, json};

const URI: &str = "ui://mydrawers/note-view/v1";
const MIME_TYPE: &str = "text/html;profile=mcp-app";
const KEY: &str = "mydrawers/note-view";

#[tokio::test]
async fn clients_learn_which_page_shows_a_note() {
    let family = Family::new().await;
    for modern in [false, true] {
        let mut client = Client::new(&family.app, &family.owner, "notes:read").await;
        let (method, params) = if modern {
            client = client.modern();
            ("server/discover", json!({}))
        } else {
            ("initialize", initialize()["params"].clone())
        };
        let info = client.request(method, params).await;
        let extensions = &info["result"]["capabilities"]["extensions"];
        assert_eq!(
            extensions["io.modelcontextprotocol/ui"],
            json!({ "mimeTypes": [MIME_TYPE] }),
            "{info}"
        );

        let listed = client.request("tools/list", json!({})).await;
        for tool in listed["result"]["tools"].as_array().unwrap() {
            let expected = match tool["name"].as_str().unwrap() {
                "notes_read" => json!({ "ui": { "resourceUri": URI } }),
                _ => Value::Null,
            };
            assert_eq!(tool["_meta"], expected, "{tool}");
        }
    }
}

#[tokio::test]
async fn page_is_listed_and_read_as_a_resource() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "notes:read").await;
    let ui = json!({ "ui": { "prefersBorder": true } });

    let listed = client.request("resources/list", json!({})).await;
    let resources = listed["result"]["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 1);
    assert_eq!(resources[0]["uri"], URI);
    assert_eq!(resources[0]["mimeType"], MIME_TYPE);
    assert_eq!(resources[0]["_meta"], ui);

    let read = client
        .request("resources/read", json!({ "uri": URI }))
        .await;
    let page = &read["result"]["contents"][0];
    assert_eq!(page["uri"], URI);
    assert_eq!(page["mimeType"], MIME_TYPE);
    assert_eq!(page["_meta"], ui);

    for uri in ["ui://mydrawers/note-view/v2", "ui://mydrawers/note-view"] {
        let refused = client.request("resources/read", json!({ "uri": uri }));
        assert_eq!(refused.await["error"]["code"], -32002, "{uri}");
    }
}

#[tokio::test]
async fn page_needs_a_token() {
    let family = Family::new().await;
    let read = message(common::mcp::LEGACY, "resources/read", json!({ "uri": URI }));
    let request = common::mcp::post()
        .header("host", "localhost:8080")
        .body(common::mcp::body(&read));
    let response = family.app.send(request.unwrap()).await;
    assert_eq!(response.status(), 401);
}

#[tokio::test]
async fn page_is_one_file_that_loads_nothing() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "notes:read").await;
    let read = client
        .request("resources/read", json!({ "uri": URI }))
        .await;
    let page = read["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(page.starts_with("<!doctype html>"));
    for included in ["ui/initialize", "function safeCopy", ":focus-visible"] {
        assert!(page.contains(included), "{included}");
    }
    for loading in [
        "://", "src=", "href=", "url(", "@import", "import(", "fetch(", "{%", "<link", "eval(",
    ] {
        assert!(!page.contains(loading), "{loading}");
    }
    // The text of a note must have no way to become HTML in the page.
    for unsafe_sink in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
    ] {
        assert!(!page.contains(unsafe_sink), "{unsafe_sink}");
    }
}

/// Askama would take these in an included file for its own syntax.
#[test]
fn included_files_have_no_template_syntax() {
    let source = |name: &str| {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/mcp-apps");
        std::fs::read_to_string(format!("{folder}/{name}")).unwrap()
    };
    let page = source("note-view.html");
    let included = page.split("{% include \"").skip(1);
    let names: Vec<&str> = included
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    assert_eq!(names.len(), 4, "{names:?}");
    for name in names {
        let text = source(name);
        for syntax in ["{{", "{%", "{#"] {
            assert!(!text.contains(syntax), "{syntax} in {name}");
        }
    }
}

#[tokio::test]
async fn result_has_the_note_as_safe_html_only_for_the_page() {
    let family = Family::new().await;
    let hostile = "# Hi\n\n<script>alert(1)</script> <img src=x onerror=alert(1)>\n\n\
        <b style=\"x\" hx-get=\"/\" data-hx-get=\"/\">x</b> [x](JavaScript:alert(1)) \
        ![photo](https://example.com/a.png)";
    let title = "<b>Plan</b>";
    let note = family.note(title, hostile, Shared).await;
    let id = json!({ "id": note.info.id });

    let legacy = Client::new(&family.app, &family.member, "notes:read").await;
    let modern = Client::new(&family.app, &family.member, "notes:read").await;
    for client in [legacy, modern.modern()] {
        let result = client.call("notes_read", id.clone()).await;
        let (metadata, text) = client.read(id.clone()).await;
        assert_eq!(text, hostile);
        assert!(!result["content"].to_string().contains("<h1>"));

        let mut view = result["_meta"][KEY].clone();
        let html = view.as_object_mut().unwrap().remove("html").unwrap();
        // The page shows these as text.
        assert_eq!(view, metadata);
        assert_eq!(view["title"], title);
        assert_eq!(view["owner"], "Ana");
        assert_eq!(view["owned_by_you"], false);

        let html = html.as_str().unwrap();
        assert!(html.starts_with("<h1>Hi</h1>"), "{html}");
        assert!(html.contains("&lt;script&gt;") && html.contains("photo"));
        for unsafe_html in ["<script", "<img", "<b", "href", "example.com"] {
            assert!(!html.contains(unsafe_html), "{unsafe_html}: {html}");
        }
    }
}

#[tokio::test]
async fn html_that_is_too_long_is_not_sent() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "notes:read").await;
    // Each `<` takes four bytes as HTML. The paragraph around them takes eight more.
    let fits = (128 * 1024 - 8) / 4;
    for (length, sent) in [(fits, true), (fits + 1, false)] {
        let content = "<".repeat(length);
        let note = family.note("Long", &content, Private).await;
        let id = json!({ "id": note.info.id });
        let result = client.call("notes_read", id.clone()).await;
        assert_eq!(result["_meta"][KEY].is_object(), sent, "{length}");
        assert_eq!(client.read(id).await.1, content);
    }
}

#[tokio::test]
async fn refusal_says_nothing_to_the_page() {
    let family = Family::new().await;
    let note = family.note("Secret", "text", Private).await;
    let client = Client::new(&family.app, &family.member, "notes:read").await;
    let refused = client
        .call("notes_read", json!({ "id": note.info.id }))
        .await;
    assert_eq!(refused["isError"], true);
    assert!(refused["_meta"][KEY].is_null(), "{refused}");
}

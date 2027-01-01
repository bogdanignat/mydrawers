//! MCP as raw JSON-RPC, in the forms that clients send it.

use axum::{
    body::Body,
    http::{Request, header, request::Builder},
};
use mydrawers::{
    auth::{mcp_token, scopes::Scopes},
    notes::model::Actor,
};
use rmcp::serde_json::{Value, from_str, json};
use sqlx::SqlitePool;

use super::{TestApp, text};

/// The first version without `initialize`: every request describes the client.
pub const MODERN: &str = "2026-07-28";
pub const LEGACY: &str = "2025-11-25";
pub const TOKEN_NAME: &str = "Assistant";
pub const SKILL: &str = "skill://memory/SKILL.md";
/// They belong to no module, so every token with access to something has them.
pub const MEMORY_TOOLS: [&str; 5] = [
    "memory_delete",
    "memory_list",
    "memory_save",
    "memory_start",
    "memory_update",
];

pub async fn token(db: &SqlitePool, user_id: &str, scopes: &str) -> String {
    let scopes = Scopes::parse(scopes).unwrap();
    let created = mcp_token::create(db, user_id, TOKEN_NAME, &scopes, None).await;
    created.unwrap().1.expose().to_owned()
}

pub fn message(version: &str, method: &str, mut params: Value) -> Value {
    if version == MODERN {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": MODERN,
            "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "1" },
            "io.modelcontextprotocol/clientCapabilities": {},
        });
    }
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

pub fn initialize() -> Value {
    let params = json!({
        "protocolVersion": LEGACY,
        "capabilities": {},
        "clientInfo": { "name": "test", "version": "1" },
    });
    message(LEGACY, "initialize", params)
}

/// A POST to `/mcp` with everything but a body and a token.
pub fn post() -> Builder {
    Request::post("/mcp")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header(header::CONTENT_TYPE, "application/json")
}

pub struct Client<'a> {
    app: &'a TestApp,
    token: String,
    version: &'static str,
}

impl<'a> Client<'a> {
    pub async fn new(app: &'a TestApp, actor: &Actor, scopes: &str) -> Self {
        Self {
            app,
            token: token(&app.state.db, &actor.user.id, scopes).await,
            version: LEGACY,
        }
    }

    /// With a token that already exists.
    pub fn with_token(app: &'a TestApp, token: &str) -> Self {
        Self {
            app,
            token: token.to_owned(),
            version: LEGACY,
        }
    }

    pub fn modern(self) -> Self {
        let version = MODERN;
        Self { version, ..self }
    }

    /// The whole JSON-RPC response.
    pub async fn request(&self, method: &str, params: Value) -> Value {
        let mut request = post()
            .header(header::HOST, "localhost:8080")
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .header("mcp-protocol-version", self.version);
        if self.version == MODERN {
            request = request.header("mcp-method", method);
            if let Some(name) = params["name"].as_str().or(params["uri"].as_str()) {
                request = request.header("mcp-name", name);
            }
        }
        let message = message(self.version, method, params).to_string();
        let response = self.app.send(request.body(message.into()).unwrap()).await;
        let body = text(response).await;
        from_str(&body).unwrap_or_else(|_| panic!("{body}"))
    }

    /// The result of a tool, which may be an error.
    pub async fn call(&self, tool: &str, arguments: Value) -> Value {
        let params = json!({ "name": tool, "arguments": arguments });
        let response = self.request("tools/call", params).await;
        assert!(response["result"].is_object(), "{response}");
        response["result"].clone()
    }

    /// The structured content of a tool that has to succeed.
    pub async fn ok(&self, tool: &str, arguments: Value) -> Value {
        let result = self.call(tool, arguments).await;
        assert_eq!(result["isError"], false, "{result}");
        let structured = &result["structuredContent"];
        let text: Value = from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(&text, structured);
        structured.clone()
    }

    /// The metadata and the text that `notes_read` returns.
    pub async fn read(&self, arguments: Value) -> (Value, String) {
        let result = self.call("notes_read", arguments).await;
        assert_eq!(result["isError"], false, "{result}");
        // Some clients would show the model only this, without the text.
        assert!(result.get("structuredContent").is_none(), "{result}");
        let blocks = result["content"].as_array().unwrap();
        let [metadata, text] = &blocks[..] else {
            panic!("{result}");
        };
        let metadata = from_str(metadata["text"].as_str().unwrap()).unwrap();
        (metadata, text["text"].as_str().unwrap().to_owned())
    }

    /// The message of a tool that has to fail.
    pub async fn refused(&self, tool: &str, arguments: Value) -> String {
        let result = self.call(tool, arguments).await;
        assert_eq!(result["isError"], true, "{result}");
        result["content"][0]["text"].as_str().unwrap().to_owned()
    }

    pub async fn tool_names(&self) -> Vec<String> {
        let response = self.request("tools/list", json!({})).await;
        let tools = response["result"]["tools"].as_array().unwrap();
        let names = tools.iter().map(|tool| tool["name"].as_str().unwrap());
        names.map(str::to_owned).collect()
    }
}

pub fn body(message: &Value) -> Body {
    message.to_string().into()
}

//! MCP Events: subscriptions through `/mcp`, and the webhooks that they cause.

#[path = "../common/mod.rs"]
mod common;

mod attempts;
mod helpers;
mod news;
mod protocol;
mod refusals;
mod stopping;

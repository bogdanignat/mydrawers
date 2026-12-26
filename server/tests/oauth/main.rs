//! The OAuth server for `/mcp`, used like a client and a browser use it.

#[path = "../common/mod.rs"]
mod common;

mod approval;
mod authorize;
mod connected_apps;
mod connection;
mod documents;
mod end_to_end;
mod registration;
mod tokens;

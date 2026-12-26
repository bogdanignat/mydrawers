//! Sign-in with Google, against a local OpenID Connect provider.

#[path = "../common/mod.rs"]
mod common;

mod accounts;
mod discovery;
mod linking;
mod provider;
mod sign_in;
mod tokens;

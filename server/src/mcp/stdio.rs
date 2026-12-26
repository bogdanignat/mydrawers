//! MCP for a client that starts `mydrawers mcp` itself. It can run next to the web server.

use anyhow::{Context, ensure};
use rmcp::{ServiceExt, service::ServerInitializeError, transport::stdio_pipes};

use super::{caller::CallerSource, server::Server};
use crate::{
    auth::bearer,
    config::{Config, Module},
    db,
};

/// Returns when the client closes stdin.
pub async fn run(config: Config) -> anyhow::Result<()> {
    ensure!(
        config.modules.contains(&Module::Notes),
        "the notes module is not enabled"
    );
    let token = config.mcp_token.context("MYDRAWERS_TOKEN is not set")?;
    let path = &config.database_path;
    // Opening it would create an empty database.
    ensure!(path.exists(), "there is no database at {}", path.display());

    let db = db::open(path).await?;
    let identity = bearer::identify(&db, token.expose()).await?;
    ensure!(
        identity.is_some(),
        "the token in MYDRAWERS_TOKEN is not valid"
    );
    let server = Server::new(db.clone(), CallerSource::Token(token));
    match server.serve(stdio_pipes()).await {
        Ok(running) => {
            running.waiting().await?;
        }
        // The client left before its first request.
        Err(ServerInitializeError::ConnectionClosed(_)) => {}
        Err(error) => return Err(error.into()),
    }
    db.close().await;
    Ok(())
}

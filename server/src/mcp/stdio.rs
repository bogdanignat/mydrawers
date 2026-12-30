//! MCP for a client that starts `mydrawers mcp` itself. It can run next to the web server.

use anyhow::{Context, ensure};
use rmcp::{ServiceExt, service::ServerInitializeError, transport::stdio_pipes};

use super::{
    caller::CallerSource,
    server::{Downloads, Server},
};
use crate::{
    auth::mcp_token, config::Config, db, drawers::files, outbound::download, storage::Storage,
};

/// Returns when the client closes stdin.
pub async fn run(config: Config) -> anyhow::Result<()> {
    let token = config.mcp_token.context("MYDRAWERS_TOKEN is not set")?;
    let path = &config.database_path;
    // Opening it would create an empty database.
    ensure!(path.exists(), "there is no database at {}", path.display());

    let db = db::open(path).await?;
    // Not `bearer::identify`: OAuth access tokens are only for the HTTP address they were issued for.
    let accepted = mcp_token::authenticate(&db, token.expose()).await?;
    ensure!(
        accepted.is_some(),
        "the token in MYDRAWERS_TOKEN is not valid"
    );
    let callers = CallerSource::Token(token);
    let storage = config.s3.map(Storage::s3).transpose()?;
    let server = Server::new(
        db.clone(),
        &config.public_url,
        &config.modules,
        callers,
        storage,
        Downloads {
            download: download::from_internet(),
            slots: files::slots_for_apps(),
        },
        None,
    );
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

//! Commands for whoever has access to the server itself; they also work while it is running.

use std::io::Write;

use anyhow::{Context, anyhow, ensure};
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};

use crate::{
    auth::{input, password},
    backup,
    config::Config,
    db,
    repo::{login_attempts, mcp_tokens, oauth_grants, sessions, users},
    secret::Secret,
};

/// Returns the new random password, usable at once even if the login was rate limited.
/// Everything opened with the old one stops working, and so does the linked Google account.
pub async fn reset_password(config: &Config, email: &str) -> anyhow::Result<Secret> {
    let path = &config.database_path;
    // Opening it would create an empty database.
    ensure!(path.exists(), "there is no database at {}", path.display());
    let email = input::email(email).map_err(|reason| anyhow!(reason))?;
    let new_password = Secret::random("")?;
    let password_hash = password::hash(new_password.expose()).await?;

    let db = db::open(path).await?;
    let mut tx = db::begin_write(&db).await?;
    let user_id = users::reset_password(&mut *tx, &email, &password_hash)
        .await?
        .ok_or_else(|| anyhow!("no user has the email {email}"))?;
    sessions::delete_for_user(&mut *tx, &user_id).await?;
    mcp_tokens::revoke_all(&mut *tx, &user_id).await?;
    oauth_grants::revoke_all(&mut *tx, &user_id).await?;
    login_attempts::delete_for_email(&mut *tx, &email).await?;
    tx.commit().await?;
    db.close().await;
    Ok(new_password)
}

/// Writes a copy of the whole database to `output`, and nothing else.
pub async fn backup(config: &Config, output: &mut impl Write) -> anyhow::Result<()> {
    let path = &config.database_path;
    ensure!(path.exists(), "there is no database at {}", path.display());
    // Not `db::open`, which can migrate the database and, when it closes, run a checkpoint.
    let options = SqliteConnectOptions::new().filename(path).read_only(true);
    let db = SqlitePool::connect_with(options)
        .await
        .with_context(|| format!("cannot open the database {}", path.display()))?;
    backup::write(&db, output).await?;
    db.close().await;
    Ok(())
}

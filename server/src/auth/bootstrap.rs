//! Creation of the first admin, from the environment or through the setup page.

use anyhow::{Context, anyhow, bail};
use sqlx::SqlitePool;

use super::{input, password};
use crate::{
    config::Config,
    db,
    repo::{
        setup_token,
        users::{self, Role},
    },
    secret::{Secret, token_hash},
};

/// Runs at every start; does nothing once a user exists.
pub async fn run(db: &SqlitePool, config: &Config) -> anyhow::Result<()> {
    if users::any_exists(db).await? {
        return Ok(());
    }
    match (&config.admin_email, &config.admin_password) {
        (Some(email), Some(password)) => create_from_env(db, email, password).await,
        (None, None) => offer_setup_page(db, config).await,
        _ => bail!("set both MYDRAWERS_ADMIN_EMAIL and MYDRAWERS_ADMIN_PASSWORD, or neither"),
    }
}

async fn create_from_env(db: &SqlitePool, email: &str, password: &Secret) -> anyhow::Result<()> {
    let email = input::email(email)
        .map_err(|reason| anyhow!(reason))
        .context("MYDRAWERS_ADMIN_EMAIL is invalid")?;
    input::new_password(password.expose())
        .map_err(|reason| anyhow!(reason))
        .context("MYDRAWERS_ADMIN_PASSWORD is invalid")?;
    let password_hash = password::hash(password.expose()).await?;
    let created = create_first_admin(db, None, &email, "Admin", &password_hash).await?;
    if created.is_some() {
        tracing::info!("created the first admin from the environment");
    }
    Ok(())
}

async fn offer_setup_page(db: &SqlitePool, config: &Config) -> anyhow::Result<()> {
    let token = Secret::random("")?;
    let mut tx = db::begin_write(db).await?;
    if users::any_exists(&mut *tx).await? {
        return Ok(());
    }
    setup_token::replace(&mut *tx, token_hash(token.expose())).await?;
    tx.commit().await?;
    // The only secret that is ever logged: reading the log proves who owns the server.
    tracing::info!(
        "no users yet: open {}/setup and use the setup token {}",
        config.public_url,
        token.expose()
    );
    Ok(())
}

/// Returns the new user's id, or `None` if a user already exists or the setup token is not valid.
pub async fn create_first_admin(
    db: &SqlitePool,
    setup_token: Option<&str>,
    email: &str,
    name: &str,
    password_hash: &str,
) -> sqlx::Result<Option<String>> {
    let mut tx = db::begin_write(db).await?;
    if users::any_exists(&mut *tx).await? {
        return Ok(None);
    }
    if let Some(token) = setup_token
        && !setup_token::matches(&mut *tx, token_hash(token)).await?
    {
        return Ok(None);
    }
    let id = users::insert(
        &mut *tx,
        email,
        name,
        Role::Admin,
        Some(password_hash),
        None,
    )
    .await?;
    setup_token::delete(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some(id))
}

use sqlx::SqliteExecutor;

use crate::db::now;

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum ClientKind {
    /// Has registered itself.
    Dcr,
    /// Described by the document at its id, which is a URL.
    Cimd,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Client {
    pub client_id: String,
    pub kind: ClientKind,
    /// Whatever the client calls itself.
    pub name: String,
    #[sqlx(try_from = "String")]
    pub redirect_uris: RedirectUris,
    /// When the document was read; `None` for `Dcr`.
    pub fetched_at: Option<i64>,
}

/// Stored as a JSON array.
#[derive(Debug, Clone)]
pub struct RedirectUris(pub Vec<String>);

impl TryFrom<String> for RedirectUris {
    type Error = serde_json::Error;

    fn try_from(json: String) -> Result<Self, Self::Error> {
        serde_json::from_str(&json).map(Self)
    }
}

pub async fn find(db: impl SqliteExecutor<'_>, client_id: &str) -> sqlx::Result<Option<Client>> {
    sqlx::query_as(
        "SELECT client_id, kind, name, redirect_uris, fetched_at
         FROM oauth_clients WHERE client_id = ?",
    )
    .bind(client_id)
    .fetch_optional(db)
    .await
}

/// Inserts the client, or updates what its document says.
pub async fn save(db: impl SqliteExecutor<'_>, client: &Client) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at, fetched_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (client_id) DO UPDATE SET
             name = excluded.name,
             redirect_uris = excluded.redirect_uris,
             fetched_at = excluded.fetched_at",
    )
    .bind(&client.client_id)
    .bind(client.kind)
    .bind(&client.name)
    .bind(serde_json::json!(client.redirect_uris.0).to_string())
    .bind(now())
    .bind(client.fetched_at)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn mark_used(db: impl SqliteExecutor<'_>, client_id: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE oauth_clients SET last_used_at = ? WHERE client_id = ?")
        .bind(now())
        .bind(client_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Deletes the clients that nobody has approved and that are not newer than `until`.
pub async fn delete_unused(db: impl SqliteExecutor<'_>, until: i64) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM oauth_clients
         WHERE last_used_at IS NULL AND coalesce(fetched_at, created_at) <= ?",
    )
    .bind(until)
    .execute(db)
    .await?;
    Ok(())
}

/// Of the clients of this kind that nobody has approved, keeps only the newest `kept`.
pub async fn trim_unused(
    db: impl SqliteExecutor<'_>,
    kind: ClientKind,
    kept: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM oauth_clients WHERE client_id IN (
             SELECT client_id FROM oauth_clients WHERE kind = ? AND last_used_at IS NULL
             ORDER BY created_at DESC, client_id DESC LIMIT -1 OFFSET ?)",
    )
    .bind(kind)
    .bind(kept)
    .execute(db)
    .await?;
    Ok(())
}

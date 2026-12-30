use sqlx::SqliteExecutor;

/// Of `grant_id` and `token_id`, exactly one is set.
#[derive(sqlx::FromRow)]
pub struct UploadLink {
    pub item_id: String,
    pub user_id: String,
    pub grant_id: Option<String>,
    pub token_id: Option<String>,
    pub label: String,
    pub name: String,
    pub size_bytes: i64,
}

pub async fn insert(
    db: impl SqliteExecutor<'_>,
    token_hash: Vec<u8>,
    link: &UploadLink,
    expires_at: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO drawer_upload_links
             (token_hash, item_id, user_id, grant_id, token_id, label, name, size_bytes, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(token_hash)
    .bind(&link.item_id)
    .bind(&link.user_id)
    .bind(&link.grant_id)
    .bind(&link.token_id)
    .bind(&link.label)
    .bind(&link.name)
    .bind(link.size_bytes)
    .bind(expires_at)
    .execute(db)
    .await?;
    Ok(())
}

/// Whether there is such a link that has not expired. Only reads, so it never waits for a writer.
pub async fn exists(
    db: impl SqliteExecutor<'_>,
    token_hash: &[u8],
    now: i64,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM drawer_upload_links WHERE token_hash = ? AND expires_at > ?)",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_one(db)
    .await
}

/// Deletes the link and returns it, in a single statement: of two requests, only one gets it. `None` if
/// it has expired.
pub async fn take(
    db: impl SqliteExecutor<'_>,
    token_hash: Vec<u8>,
    now: i64,
) -> sqlx::Result<Option<UploadLink>> {
    sqlx::query_as(
        "DELETE FROM drawer_upload_links WHERE token_hash = ? AND expires_at > ?
         RETURNING item_id, user_id, grant_id, token_id, label, name, size_bytes",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(db)
    .await
}

pub async fn count(db: impl SqliteExecutor<'_>, user_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM drawer_upload_links WHERE user_id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await
}

/// Of all users.
pub async fn delete_expired(db: impl SqliteExecutor<'_>, now: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM drawer_upload_links WHERE expires_at <= ?")
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

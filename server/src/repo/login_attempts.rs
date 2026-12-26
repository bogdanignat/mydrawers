use sqlx::SqliteExecutor;

/// How many attempts are recorded, and when the oldest was made.
#[derive(sqlx::FromRow)]
pub struct Usage {
    pub email_ip: i64,
    pub email_ip_oldest: Option<i64>,
    pub ip: i64,
    pub ip_oldest: Option<i64>,
    pub email: i64,
    pub email_oldest: Option<i64>,
}

/// Looks only at the attempts made after `since`.
pub async fn usage(
    db: impl SqliteExecutor<'_>,
    email: &str,
    ip: &str,
    since: i64,
) -> sqlx::Result<Usage> {
    sqlx::query_as(
        "SELECT
             COUNT(*) FILTER (WHERE email = ?1 AND ip = ?2) AS email_ip,
             MIN(created_at) FILTER (WHERE email = ?1 AND ip = ?2) AS email_ip_oldest,
             COUNT(*) FILTER (WHERE ip = ?2) AS ip,
             MIN(created_at) FILTER (WHERE ip = ?2) AS ip_oldest,
             COUNT(*) FILTER (WHERE email = ?1) AS email,
             MIN(created_at) FILTER (WHERE email = ?1) AS email_oldest
         FROM login_attempts WHERE (email = ?1 OR ip = ?2) AND created_at > ?3",
    )
    .bind(email)
    .bind(ip)
    .bind(since)
    .fetch_one(db)
    .await
}

/// Returns the id of the new row, which is higher than all previous ones.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    email: &str,
    ip: &str,
    created_at: i64,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO login_attempts (email, ip, created_at) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(email)
    .bind(ip)
    .bind(created_at)
    .fetch_one(db)
    .await
}

pub async fn delete_until(db: impl SqliteExecutor<'_>, created_at: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM login_attempts WHERE created_at <= ?")
        .bind(created_at)
        .execute(db)
        .await?;
    Ok(())
}

/// Deletes the attempt `last_id` and the earlier ones of the same email and address.
pub async fn delete_up_to(
    db: impl SqliteExecutor<'_>,
    email: &str,
    ip: &str,
    last_id: i64,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM login_attempts WHERE email = ? AND ip = ? AND id <= ?")
        .bind(email)
        .bind(ip)
        .bind(last_id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn delete_for_email(db: impl SqliteExecutor<'_>, email: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM login_attempts WHERE email = ?")
        .bind(email)
        .execute(db)
        .await?;
    Ok(())
}

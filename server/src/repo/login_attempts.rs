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

pub async fn usage(db: impl SqliteExecutor<'_>, email: &str, ip: &str) -> sqlx::Result<Usage> {
    sqlx::query_as(
        "SELECT
             COUNT(*) FILTER (WHERE email = ?1 AND ip = ?2) AS email_ip,
             MIN(created_at) FILTER (WHERE email = ?1 AND ip = ?2) AS email_ip_oldest,
             COUNT(*) FILTER (WHERE ip = ?2) AS ip,
             MIN(created_at) FILTER (WHERE ip = ?2) AS ip_oldest,
             COUNT(*) FILTER (WHERE email = ?1) AS email,
             MIN(created_at) FILTER (WHERE email = ?1) AS email_oldest
         FROM login_attempts WHERE email = ?1 OR ip = ?2",
    )
    .bind(email)
    .bind(ip)
    .fetch_one(db)
    .await
}

pub async fn insert(
    db: impl SqliteExecutor<'_>,
    email: &str,
    ip: &str,
    created_at: i64,
) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO login_attempts (email, ip, created_at) VALUES (?, ?, ?)")
        .bind(email)
        .bind(ip)
        .bind(created_at)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn delete_until(db: impl SqliteExecutor<'_>, created_at: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM login_attempts WHERE created_at <= ?")
        .bind(created_at)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn delete_for(db: impl SqliteExecutor<'_>, email: &str, ip: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM login_attempts WHERE email = ? AND ip = ?")
        .bind(email)
        .bind(ip)
        .execute(db)
        .await?;
    Ok(())
}

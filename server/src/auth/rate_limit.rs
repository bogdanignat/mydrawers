use sqlx::SqlitePool;

use crate::{
    db::{self, now},
    repo::login_attempts,
};

const WINDOW: i64 = 15 * 60;
const PER_EMAIL_AND_IP: i64 = 5;
const PER_IP: i64 = 20;
const PER_EMAIL: i64 = 50;

/// Counts the attempt as failed until `forgive`, before the password is checked, so parallel
/// requests cannot pass the limit together. Over the limit it returns the seconds to wait.
pub async fn reserve(db: &SqlitePool, email: &str, ip: &str) -> sqlx::Result<Option<i64>> {
    let mut tx = db::begin_write(db).await?;
    let now = now();
    login_attempts::delete_until(&mut *tx, now - WINDOW).await?;

    let usage = login_attempts::usage(&mut *tx, email, ip).await?;
    let retry_after = [
        (usage.email_ip, usage.email_ip_oldest, PER_EMAIL_AND_IP),
        (usage.ip, usage.ip_oldest, PER_IP),
        (usage.email, usage.email_oldest, PER_EMAIL),
    ]
    .into_iter()
    .filter(|(count, _, limit)| count >= limit)
    // The oldest attempt is the first to leave the window and make room.
    .filter_map(|(_, oldest, _)| Some(oldest? + WINDOW - now))
    .max();

    if retry_after.is_none() {
        login_attempts::insert(&mut *tx, email, ip, now).await?;
    }
    tx.commit().await?;
    Ok(retry_after)
}

pub async fn forgive(db: &SqlitePool, email: &str, ip: &str) -> sqlx::Result<()> {
    login_attempts::delete_for(db, email, ip).await
}

use sqlx::{SqliteConnection, SqlitePool};

use crate::{
    db::{self, now},
    repo::login_attempts,
};

const WINDOW: i64 = 15 * 60;
const PER_EMAIL_AND_IP: i64 = 5;
const PER_IP: i64 = 20;
const PER_EMAIL: i64 = 50;

pub enum Reservation {
    /// Carries the id that `forgive` needs.
    Made(i64),
    Limited {
        retry_after: i64,
    },
}

/// Counts the attempt as failed until `forgive`, before the password is checked, so parallel
/// requests cannot pass the limit together.
pub async fn reserve(db: &SqlitePool, email: &str, ip: &str) -> sqlx::Result<Reservation> {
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

    let reservation = match retry_after {
        Some(retry_after) => Reservation::Limited { retry_after },
        None => Reservation::Made(login_attempts::insert(&mut *tx, email, ip, now).await?),
    };
    tx.commit().await?;
    Ok(reservation)
}

/// Later attempts stay counted: their passwords may not have been checked yet.
pub async fn forgive(
    db: &mut SqliteConnection,
    email: &str,
    ip: &str,
    attempt_id: i64,
) -> sqlx::Result<()> {
    login_attempts::delete_up_to(db, email, ip, attempt_id).await
}

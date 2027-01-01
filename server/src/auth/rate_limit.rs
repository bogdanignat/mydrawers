use sqlx::{SqliteConnection, SqlitePool};

use crate::{
    db::{self, now},
    repo::login_attempts,
};

const WINDOW: i64 = 15 * 60;
const PER_EMAIL_AND_IP: i64 = 5;
const PER_IP: i64 = 20;
const PER_EMAIL: i64 = 50;
const GOOGLE_STARTS_PER_IP: i64 = 30;
/// Longer than `WINDOW`, so rows are kept for this long.
const LONG_WINDOW: i64 = 60 * 60;
const REGISTRATIONS_PER_IP: i64 = 10;
const VERIFICATIONS_PER_USER: i64 = 20;
const DOCUMENT_READS_PER_USER: i64 = 20;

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
    let limits = [PER_EMAIL_AND_IP, PER_IP, PER_EMAIL];
    reserve_within(db, email, ip, WINDOW, limits).await
}

/// Every start of a Google sign-in stores a row. The key is neither an email nor an address, so
/// these are counted apart from the password attempts.
pub async fn reserve_google_start(db: &SqlitePool, ip: &str) -> sqlx::Result<Reservation> {
    let key = format!("google:{ip}");
    reserve_within(db, &key, &key, WINDOW, [GOOGLE_STARTS_PER_IP; 3]).await
}

/// Anyone can register an OAuth client; also counted apart.
pub async fn reserve_registration(db: &SqlitePool, ip: &str) -> sqlx::Result<Reservation> {
    let key = format!("register:{ip}");
    let limits = [REGISTRATIONS_PER_IP; 3];
    reserve_within(db, &key, &key, LONG_WINDOW, limits).await
}

/// Every verification of a webhook sends a request to an address that the app has chosen; also counted
/// apart.
pub async fn reserve_verification(db: &SqlitePool, user_id: &str) -> sqlx::Result<Reservation> {
    let key = format!("webhook:{user_id}");
    let limits = [VERIFICATIONS_PER_USER; 3];
    reserve_within(db, &key, &key, LONG_WINDOW, limits).await
}

/// Every read of the document of an OAuth client sends a request to an address that a stranger has
/// chosen; also counted apart.
pub async fn reserve_document_read(db: &SqlitePool, user_id: &str) -> sqlx::Result<Reservation> {
    let key = format!("document:{user_id}");
    let limits = [DOCUMENT_READS_PER_USER; 3];
    reserve_within(db, &key, &key, LONG_WINDOW, limits).await
}

/// The limits are per email and address together, per address and per email.
async fn reserve_within(
    db: &SqlitePool,
    email: &str,
    ip: &str,
    window: i64,
    [per_email_and_ip, per_ip, per_email]: [i64; 3],
) -> sqlx::Result<Reservation> {
    let mut tx = db::begin_write(db).await?;
    let now = now();
    login_attempts::delete_until(&mut *tx, now - LONG_WINDOW).await?;

    let usage = login_attempts::usage(&mut *tx, email, ip, now - window).await?;
    let retry_after = [
        (usage.email_ip, usage.email_ip_oldest, per_email_and_ip),
        (usage.ip, usage.ip_oldest, per_ip),
        (usage.email, usage.email_oldest, per_email),
    ]
    .into_iter()
    .filter(|(count, _, limit)| count >= limit)
    // The oldest attempt is the first to leave the window and make room.
    .filter_map(|(_, oldest, _)| Some(oldest? + window - now))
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

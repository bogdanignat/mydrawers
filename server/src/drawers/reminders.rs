//! Tells everyone who sees a drawer, in his inbox, that the date of an item is near. Nothing has to be
//! taken back from the inbox when an item changes: what no longer holds is left out when it is read.

use chrono::{DateTime, Days, NaiveDate, TimeDelta, TimeZone};
use chrono_tz::Tz;
use sqlx::SqliteConnection;

use super::repository::reminders::{self, Candidate};
pub use super::repository::reminders::{find_open, unacknowledged, unsent};

pub(super) const MAX_DAYS_BEFORE: i64 = 365;
/// Shorter than the inbox keeps its items, so that a confirmed one that was cleaned up never comes back.
const DRAWER_WINDOW_SECONDS: i64 = 14 * 24 * 60 * 60;
/// In the time zone of each user, or in UTC if he has not set one.
const HOUR: u32 = 9;

/// Puts the reminders that came until `now` in the inbox of one user, or of all. It can be repeated:
/// nobody gets the same one twice.
pub async fn add(tx: &mut SqliteConnection, user_id: Option<&str>, now: i64) -> sqlx::Result<()> {
    let oldest = now - DRAWER_WINDOW_SECONDS;
    let day = |moment| DateTime::from_timestamp_secs(moment).unwrap_or_default();
    // A local date is at most one day away from the one in UTC.
    let first = day(oldest).date_naive() - Days::new(1);
    let last = day(now).date_naive() + TimeDelta::days(MAX_DAYS_BEFORE + 1);
    let days = (&*first.to_string(), &*last.to_string());
    for candidate in reminders::candidates(&mut *tx, user_id, days).await? {
        if let Some(at) = moment(&candidate).filter(|at| (oldest..=now).contains(at)) {
            reminders::insert(&mut *tx, &candidate, at, now).await?;
        }
    }
    Ok(())
}

/// In the morning of its day, or when the reminder was set, if that was later. `None` if the date had
/// already passed then.
fn moment(candidate: &Candidate) -> Option<i64> {
    let timezone = candidate.timezone.as_ref();
    let timezone: Tz = timezone
        .and_then(|name| name.parse().ok())
        .unwrap_or(Tz::UTC);
    let since = candidate.remind_since;
    let set_on = DateTime::from_timestamp_secs(since)?.with_timezone(&timezone);
    let due_on: NaiveDate = candidate.due_on.parse().ok()?;
    if due_on < set_on.date_naive() {
        return None;
    }
    let day = due_on - TimeDelta::days(candidate.remind_days_before);
    let morning = timezone.from_local_datetime(&day.and_hms_opt(HOUR, 0, 0)?);
    Some(morning.earliest()?.timestamp().max(since))
}

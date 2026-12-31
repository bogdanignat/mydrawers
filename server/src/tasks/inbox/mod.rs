//! What a user has to be told: one place, read by all his AI apps. What one of them confirms is
//! confirmed for all. It belongs to tasks and to drawers: each app reads and confirms only the kinds of
//! the modules that it has access to.

pub(super) mod events;
mod kind;
pub mod open;
mod reminders;

use chrono::{DateTime, NaiveDate};
use chrono_tz::Tz;
use sqlx::SqlitePool;

use super::{
    Result, input,
    model::Actor,
    repository::inbox::{self, Row},
    schedule::parse_date,
};
use crate::{
    actor::begin_write,
    db::now,
    drawers::{model::DueItem, reminders as due_items},
    repo::members,
};
pub use kind::{Kind, is_used_by};
pub use open::Notice;
pub use reminders::{add as add_reminders, collect};

const MAX_ITEMS: usize = 100;
const KEPT_SECONDS: i64 = 30 * 24 * 60 * 60;

#[derive(Debug)]
pub struct Inbox {
    /// In the time zone of the user, or in UTC if he has not set one, like all moments here.
    pub now: DateTime<Tz>,
    /// The newest first.
    pub items: Vec<Item>,
    /// There were too many, and the oldest ones are missing.
    pub truncated: bool,
}

#[derive(Debug)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub at: DateTime<Tz>,
    /// Empty for an item in a drawer, like the name.
    pub list_id: String,
    pub list_name: String,
    pub task: Option<About>,
    /// Only for `Kind::DrawerDue`.
    pub drawer: Option<DueItem>,
    /// Who shared the list or assigned the task.
    pub caused_by_name: Option<String>,
}

/// A task, on the day of the reminder, otherwise on its first day.
#[derive(Debug)]
pub struct About {
    pub id: String,
    pub title: String,
    pub day: Option<NaiveDate>,
    pub starts_at: Option<DateTime<Tz>>,
    /// Only for a reminder of a task that repeats: the day on the calendar of the task.
    pub occurs_on: Option<String>,
}

/// Everything of the kinds in `allowed`, or only the item `id` if it is still to be told. Confirms
/// nothing. `now` is in Unix seconds.
pub async fn read(
    db: &SqlitePool,
    actor: &Actor,
    id: Option<&str>,
    allowed: &[Kind],
    now: i64,
) -> Result<Inbox> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let user_id = &actor.user.id;
    let modules: Vec<_> = allowed.iter().map(|kind| kind.module()).collect();
    reminders::add(&mut tx, Some(user_id), &modules, now).await?;
    let timezone = members::timezone(&mut *tx, user_id).await?;
    let timezone = timezone.and_then(|name| name.parse().ok());
    let timezone: Tz = timezone.unwrap_or(Tz::UTC);
    // One more than shown, to know if there are others.
    let limit = MAX_ITEMS as u32 + 1;
    let rows = inbox::unacknowledged(&mut *tx, user_id, id, allowed, now, limit).await?;
    let due = match allowed.contains(&Kind::DrawerDue) {
        true => due_items::unacknowledged(&mut *tx, user_id, id, now, limit).await?,
        false => Vec::new(),
    };
    tx.commit().await?;
    let rows = rows.into_iter().map(|row| item(row, timezone));
    let due = due.into_iter().map(|row| Item {
        id: row.id,
        kind: Kind::DrawerDue,
        at: local(row.visible_at, timezone),
        list_id: String::new(),
        list_name: String::new(),
        task: None,
        drawer: Some(row.item),
        caused_by_name: None,
    });
    let mut items: Vec<_> = rows.chain(due).collect();
    items.sort_by(|a, b| (b.at, &b.id).cmp(&(a.at, &a.id)));
    let truncated = items.len() > MAX_ITEMS;
    items.truncate(MAX_ITEMS);
    Ok(Inbox {
        now: local(now, timezone),
        items,
        truncated,
    })
}

fn local(moment: i64, timezone: Tz) -> DateTime<Tz> {
    let moment = DateTime::from_timestamp_secs(moment).unwrap_or_default();
    moment.with_timezone(&timezone)
}

fn item(row: Row, timezone: Tz) -> Item {
    let schedule = row.schedule;
    let task = row.task_id.zip(row.title).map(|(id, title)| {
        let day = match &row.occurs_on {
            Some(day) => parse_date(day),
            None => schedule.first_day(),
        };
        let starts_at = day.and_then(|day| schedule.starts_on(day));
        let starts_at = starts_at.map(|start| start.with_timezone(&timezone));
        About {
            id,
            title,
            day: starts_at.map(|start| start.date_naive()).or(day),
            starts_at,
            occurs_on: row.occurs_on.filter(|_| schedule.repeat.is_some()),
        }
    });
    Item {
        id: row.id,
        kind: row.kind,
        at: local(row.visible_at, timezone),
        list_id: row.list_id,
        list_name: row.list_name,
        task,
        drawer: None,
        caused_by_name: row.caused_by_name,
    }
}

/// Returns the ids that are confirmed now. The others are left out without an error, because an item
/// also goes when its task is done. So are those of kinds that are not in `allowed`. The tasks stay as
/// they are.
pub async fn acknowledge(
    db: &SqlitePool,
    actor: &Actor,
    ids: &[String],
    allowed: &[Kind],
) -> Result<Vec<String>> {
    input::check_batch(ids.len())?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let mut confirmed = Vec::with_capacity(ids.len());
    for id in ids {
        if inbox::acknowledge(&mut *tx, &actor.user.id, id, allowed, now()).await? {
            confirmed.push(id.clone());
        }
    }
    tx.commit().await?;
    Ok(confirmed)
}

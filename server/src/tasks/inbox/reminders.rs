use sqlx::{SqliteConnection, SqlitePool};

use super::{KEPT_SECONDS, Kind};
use crate::{
    config::Module,
    db::begin_write,
    drawers,
    tasks::{
        Result,
        reminder::days_of,
        repository::{
            inbox::{self, NewItem},
            reminders,
        },
    },
};

/// After a longer stop of the server, older reminders are no longer worth telling.
const WINDOW_SECONDS: i64 = 24 * 60 * 60;

/// Puts the reminders of these modules that came until `now` in the inbox of one user, or of all. It
/// can be repeated: nobody gets the same one twice.
pub async fn collect(
    db: &SqlitePool,
    user_id: Option<&str>,
    modules: &[Module],
    now: i64,
) -> Result<()> {
    let mut tx = begin_write(db).await?;
    add(&mut tx, user_id, modules, now).await?;
    tx.commit().await?;
    Ok(())
}

/// `collect` as a part of another change.
pub async fn add(
    tx: &mut SqliteConnection,
    user_id: Option<&str>,
    modules: &[Module],
    now: i64,
) -> Result<()> {
    inbox::delete_before(&mut *tx, now - KEPT_SECONDS).await?;
    if modules.contains(&Module::Tasks) {
        add_of_tasks(&mut *tx, user_id, now).await?;
    }
    if modules.contains(&Module::Drawers) {
        drawers::reminders::add(tx, user_id, now).await?;
    }
    Ok(())
}

async fn add_of_tasks(tx: &mut SqliteConnection, user_id: Option<&str>, now: i64) -> Result<()> {
    let window = (now - WINDOW_SECONDS, now);
    let (first, last) = days_of(window);
    let days = (&*first.to_string(), &*last.to_string());
    for task in reminders::candidates(&mut *tx, user_id, days).await? {
        for (day, at) in task.schedule.reminders(task.reminder_since, window) {
            let item = NewItem {
                user_id: &task.user_id,
                kind: Kind::Reminder,
                list_id: &task.list_id,
                task_id: Some(&task.task_id),
                occurs_on: Some(&day.to_string()),
                caused_by: None,
                // With the moment, so that a task that is moved is announced again.
                cause: &format!("reminder:{}:{day}:{at}", task.task_id),
                visible_at: at,
            };
            inbox::insert(&mut *tx, &item, now).await?;
        }
    }
    Ok(())
}

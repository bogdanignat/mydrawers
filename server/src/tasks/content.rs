//! How an update changes what is written in a task.

use sqlx::SqliteConnection;

use super::{
    Error, Result, access, input,
    model::{Actor, Content, Field, List, Reminder, TaskUpdate},
};
use crate::repo::members;

/// `old` with the changes, validated.
pub(super) async fn apply(
    tx: &mut SqliteConnection,
    actor: &Actor,
    list: &List,
    old: &Content,
    update: &TaskUpdate,
) -> Result<Content> {
    if update.clear.iter().any(|field| is_given(update, *field)) {
        return Err(Error::Invalid(
            "The same field cannot be both changed and cleared.",
        ));
    }
    let clears = |field| update.clear.contains(&field);
    let reminder_time = update.reminder.as_ref().and_then(Reminder::time);
    let timezone = match update.due_time.is_some() || reminder_time.is_some() {
        true => members::timezone(&mut *tx, &actor.user.id).await?,
        false => None,
    };
    if let Some(user_id) = &update.assigned_to {
        access::check_assignee(tx, list, user_id).await?;
    }
    Ok(Content {
        // Also when it is missing: a new task cannot be without one.
        title: input::title(update.title.as_ref().unwrap_or(&old.title))?,
        details: match &update.details {
            Some(details) => input::details(details)?,
            None if clears(Field::Details) => String::new(),
            None => old.details.clone(),
        },
        schedule: old.schedule.changed(update, timezone.as_deref())?,
        assigned_to: match &update.assigned_to {
            None if clears(Field::Assignee) => None,
            None => old.assigned_to.clone(),
            new => new.clone(),
        },
    })
}

fn is_given(update: &TaskUpdate, field: Field) -> bool {
    match field {
        Field::Details => update.details.is_some(),
        Field::Due => update.due_on.is_some(),
        Field::Time => update.due_time.is_some(),
        Field::Duration => update.duration_minutes.is_some(),
        Field::Repeat => update.repeat.is_some(),
        Field::Reminder => update.reminder.is_some(),
        Field::Assignee => update.assigned_to.is_some(),
    }
}

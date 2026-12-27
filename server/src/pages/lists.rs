//! The pages of the Tasks module. They only show: lists and tasks are changed from the AI apps.

use askama::Template;
use axum::{
    Router,
    extract::{Query, State, rejection::QueryRejection},
    response::Response,
    routing::get,
};
use chrono::{NaiveDate, Weekday};
use serde::Deserialize;

use super::{Segments, WebActor, render, shell::Shell};
use crate::{
    AppState,
    error::AppError,
    notes::cursor::Cursor,
    tasks::{
        Error, access, lists,
        model::{Actor, Content, List, Status, Task, TaskFilter, TaskPage},
        service,
    },
};

const PATH: &str = "/lists";
const PAGE: u32 = 50;
const LAST_DONE: u32 = 20;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(PATH, get(all))
        .route("/lists/{id}", get(show))
}

#[derive(Template)]
#[template(path = "tasks/lists.html")]
struct ListsPage {
    shell: Shell,
    lists: Vec<List>,
}

async fn all(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
) -> Result<Response, AppError> {
    render(&ListsPage {
        shell: Shell::open(&state, &actor.user, PATH).await?,
        lists: lists::list(&state.db, &actor, false).await?,
    })
}

#[derive(Template)]
#[template(path = "tasks/list.html")]
struct ListPage {
    shell: Shell,
    list: List,
    open: Vec<Task>,
    /// Only after the last open task.
    done: Vec<Task>,
    /// Whether there are more done tasks than the page shows.
    more_done: bool,
    /// The first page, when this is another one.
    newest: Option<String>,
    older: Option<String>,
}

#[derive(Deserialize)]
struct ListQuery {
    cursor: Option<String>,
}

async fn show(
    State(state): State<AppState>,
    WebActor(actor): WebActor,
    Segments(id): Segments<String>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Response, AppError> {
    let Query(query) = query?;
    let cursor = query.cursor.as_deref().map(str::parse::<Cursor>);
    let cursor = cursor.transpose()?;
    let list = access::find_list(&state.db, &actor, &id).await?;
    let open = tasks(&state, &actor, &id, Status::Open, cursor.as_ref(), PAGE).await?;
    let done = match open.next {
        None => tasks(&state, &actor, &id, Status::Done, None, LAST_DONE).await?,
        Some(_) => TaskPage {
            tasks: Vec::new(),
            next: None,
        },
    };
    let first_page = format!("{PATH}/{}", list.id);
    render(&ListPage {
        shell: Shell::open(&state, &actor.user, PATH).await?,
        list,
        open: open.tasks,
        done: done.tasks,
        more_done: done.next.is_some(),
        older: open.next.map(|next| format!("{first_page}?cursor={next}")),
        newest: cursor.map(|_| first_page),
    })
}

async fn tasks(
    state: &AppState,
    actor: &Actor,
    list_id: &str,
    status: Status,
    cursor: Option<&Cursor>,
    limit: u32,
) -> Result<TaskPage, Error> {
    let filter = TaskFilter {
        list_id: Some(list_id.to_owned()),
        status,
        ..TaskFilter::default()
    };
    service::list(&state.db, actor, filter, cursor, limit).await
}

/// The date and time as they were written, because they are not a moment in UTC.
pub fn due(content: &Content) -> Option<String> {
    let schedule = &content.schedule;
    let day = readable(schedule.due_on.as_ref()?);
    let start = match schedule.repeat {
        Some(_) => "From",
        None => "Due",
    };
    Some(match (&schedule.due_time, &schedule.timezone) {
        (Some(time), Some(timezone)) => format!("{start} {day}, {time} ({timezone})"),
        _ => format!("{start} {day}"),
    })
}

pub fn repeats(content: &Content) -> Option<String> {
    let repeat = content.schedule.repeat.as_ref()?;
    let mut words = match repeat.weekly_on(content.schedule.due_day()?) {
        None => "Repeats every day".to_owned(),
        Some(days) => {
            let days: Vec<_> = days.iter(Weekday::Mon).map(|day| day.to_string()).collect();
            format!("Repeats every week on {}", days.join(", "))
        }
    };
    if let Some(until) = &repeat.until {
        words += &format!(" until {}", readable(until));
    }
    Some(words)
}

fn readable(date: &str) -> String {
    match date.parse::<NaiveDate>() {
        Ok(day) => day.format("%-d %b %Y").to_string(),
        Err(_) => date.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::model::{Every, Repeat};

    #[test]
    fn schedules_are_written_in_words() {
        let mut content = Content::default();
        assert_eq!((due(&content), repeats(&content)), (None, None));

        // A Monday. The time zone alone can belong to the reminder.
        content.schedule.due_on = Some("2027-01-04".to_owned());
        content.schedule.timezone = Some("Europe/Bucharest".to_owned());
        assert_eq!(due(&content).unwrap(), "Due 4 Jan 2027");
        content.schedule.due_time = Some("18:00".to_owned());
        let expected = "Due 4 Jan 2027, 18:00 (Europe/Bucharest)";
        assert_eq!(due(&content).unwrap(), expected);

        for (every, weekdays, until, expected) in [
            (Every::Daily, None, None, "Repeats every day"),
            (Every::Weekly, None, None, "Repeats every week on Mon"),
            (
                Every::Weekly,
                Some([Weekday::Fri, Weekday::Tue].into_iter().collect()),
                Some("2027-03-01".to_owned()),
                "Repeats every week on Tue, Fri until 1 Mar 2027",
            ),
        ] {
            content.schedule.repeat = Some(Repeat {
                every,
                weekdays,
                until,
            });
            assert_eq!(repeats(&content).unwrap(), expected);
        }
        assert!(due(&content).unwrap().starts_with("From 4 Jan 2027, 18:00"));
    }
}

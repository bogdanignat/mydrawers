//! What an app reads once, at the start of a conversation.

use chrono::DateTime;
use chrono_tz::Tz;
use sqlx::SqlitePool;

use super::{
    Error, Result,
    model::{Actor, MemoryPage, Visibility::Private},
    repository,
    service::page,
};
use crate::{
    actor::fold,
    repo::members::{self, Person},
};

/// For each visibility, so that the shared memories never push out the private ones.
const MAX_MEMORIES: u32 = 10;
/// The topic of the shared memories about who a member is.
const MEMBERS: &str = "Members";
const MAX_ABOUT_MEMBERS: u32 = 30;

#[derive(Debug)]
pub struct Start {
    pub me: Person,
    /// The active ones, the user included.
    pub members: Vec<Person>,
    /// In the time zone of the user, or in UTC if he has not set one.
    pub now: DateTime<Tz>,
    /// Only his own.
    pub private: MemoryPage,
    /// The shared ones with the topic `MEMBERS`, so that newer facts never push them out.
    pub about_members: MemoryPage,
    /// Without those in `about_members`.
    pub shared: MemoryPage,
}

/// All from one transaction, so that the parts fit together. `now` is in Unix seconds.
pub async fn read(db: &SqlitePool, actor: &Actor, now: i64) -> Result<Start> {
    let user_id = &actor.user.id;
    let mut tx = db.begin().await?;
    let members = members::active_people(&mut *tx).await?;
    let me = members.iter().find(|member| member.id == *user_id);
    let me = me.cloned().ok_or(Error::Forbidden)?;
    let timezone = members::timezone(&mut *tx, user_id).await?;
    let timezone = timezone.and_then(|name| name.parse().ok());
    let now = DateTime::from_timestamp_secs(now).unwrap_or_default();
    let limit = MAX_MEMORIES + 1;
    let private = repository::matching(&mut *tx, user_id, &[], Some(Private), limit).await?;
    let topic = fold(MEMBERS);
    let about_members =
        repository::shared(&mut *tx, user_id, &topic, true, MAX_ABOUT_MEMBERS + 1).await?;
    let shared = repository::shared(&mut *tx, user_id, &topic, false, limit).await?;
    Ok(Start {
        me,
        members,
        now: now.with_timezone(&timezone.unwrap_or(Tz::UTC)),
        private: page(private, MAX_MEMORIES),
        about_members: page(about_members, MAX_ABOUT_MEMBERS),
        shared: page(shared, MAX_MEMORIES),
    })
}

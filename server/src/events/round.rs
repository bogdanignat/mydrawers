//! Finds out what is new and sends one batch.

use sqlx::SqlitePool;
use tokio::task::JoinSet;

use super::{delivery, filter::Filter};
use crate::{
    db::begin_write,
    outbound::webhook::Post,
    repo::{event_deliveries, event_subscriptions},
    tasks::inbox,
};

/// Each for another receiver, so that a slow one keeps the others waiting for one request at most.
const AT_ONCE: u32 = 5;

/// `true` if something was due, so that there can be more. All state is in the database: whatever
/// one round does not finish is left for the next one.
pub async fn run(db: &SqlitePool, post: &Post, now: i64) -> anyhow::Result<bool> {
    if !event_subscriptions::any(db).await? {
        return Ok(false);
    }
    event_subscriptions::delete_ended(db, now).await?;
    if !event_subscriptions::any(db).await? {
        return Ok(false);
    }
    inbox::collect(db, None, now).await?;
    add_new(db, now).await?;

    let mut attempts = JoinSet::new();
    for due in event_deliveries::due(db, now, AT_ONCE).await? {
        attempts.spawn(delivery::attempt(db.clone(), post.clone(), due, now));
    }
    let mut progress = false;
    while let Some(attempt) = attempts.join_next().await {
        match attempt.map_err(anyhow::Error::from).flatten() {
            Ok(()) => progress = true,
            Err(error) => tracing::error!("a webhook could not be sent: {error:#}"),
        }
    }
    Ok(progress)
}

async fn add_new(db: &SqlitePool, now: i64) -> anyhow::Result<()> {
    let mut tx = begin_write(db).await?;
    for subscription in event_subscriptions::list(&mut *tx).await? {
        let Some(filter) = Filter::parse(&serde_json::from_str(&subscription.arguments)?) else {
            continue;
        };
        let user_id = &subscription.user_id;
        let (after, since) = (&subscription.after_item, subscription.created_at);
        for item in inbox::open_after(&mut *tx, user_id, now, after, since).await? {
            if filter.accepts(item.kind) {
                event_deliveries::insert(&mut *tx, &subscription.id, &item.id, now).await?;
            }
        }
    }
    Ok(tx.commit().await?)
}

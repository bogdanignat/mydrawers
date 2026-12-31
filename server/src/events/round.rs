//! Finds out what is new and sends one batch.

use sqlx::SqlitePool;
use tokio::task::JoinSet;

use super::{access, delivery, filter::Filter};
use crate::{
    config::Module,
    db::begin_write,
    outbound::webhook::Post,
    repo::{event_deliveries, event_subscriptions},
    tasks::inbox::{self, open},
};

/// Each for another receiver, so that a slow one keeps the others waiting for one request at most.
const AT_ONCE: u32 = 5;

/// `true` if something was due, so that there can be more. All state is in the database: whatever
/// one round does not finish is left for the next one. Only what belongs to these modules is sent.
pub async fn run(
    db: &SqlitePool,
    post: &Post,
    modules: &[Module],
    clock: impl Fn() -> i64 + Clone + Send + 'static,
) -> anyhow::Result<bool> {
    if !event_subscriptions::any(db).await? {
        return Ok(false);
    }
    let now = clock();
    event_subscriptions::delete_ended(db, now).await?;
    event_subscriptions::delete_old_secrets(db, now).await?;
    if !event_subscriptions::any(db).await? {
        return Ok(false);
    }
    inbox::collect(db, None, modules, now).await?;
    add_new(db, modules, now).await?;

    let mut attempts = JoinSet::new();
    for due in event_deliveries::due(db, now, AT_ONCE).await? {
        attempts.spawn(delivery::attempt(
            db.clone(),
            post.clone(),
            modules.to_vec(),
            due,
            clock.clone(),
        ));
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

async fn add_new(db: &SqlitePool, modules: &[Module], now: i64) -> anyhow::Result<()> {
    let mut tx = begin_write(db).await?;
    for subscription in event_subscriptions::list(&mut *tx).await? {
        let Some(filter) = Filter::parse(&serde_json::from_str(&subscription.arguments)?) else {
            continue;
        };
        let (user_id, grant_id) = (&subscription.user_id, &subscription.grant_id);
        let mut allowed = access::allowed_kinds(&mut *tx, user_id, grant_id, modules, now).await?;
        allowed.retain(|kind| filter.accepts(*kind));
        if allowed.is_empty() {
            continue;
        }
        for item in open::unsent(&mut tx, &subscription, &allowed, now).await? {
            event_deliveries::insert(&mut *tx, &subscription.id, &item.id, now).await?;
        }
    }
    Ok(tx.commit().await?)
}

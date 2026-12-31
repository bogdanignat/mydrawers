//! One attempt to tell one app about one item.

use axum::http::StatusCode;
use sqlx::SqlitePool;

use super::{
    access,
    message::{Recipient, problem},
};
use crate::{
    config::Module,
    db::begin_write,
    outbound::{
        Failure,
        webhook::{Message, Post, Posted},
    },
    repo::{
        event_deliveries::{self, Delivery},
        event_subscriptions,
    },
    tasks::inbox::open,
};

const MAX_ATTEMPTS: i64 = 8;
/// Doubled after every attempt.
const FIRST_PAUSE: i64 = 30;

pub async fn attempt(
    db: SqlitePool,
    post: Post,
    modules: Vec<Module>,
    delivery: Delivery,
    clock: impl Fn() -> i64,
) -> anyhow::Result<()> {
    let Some(message) = begin(&db, &modules, &delivery, clock).await? else {
        return Ok(());
    };
    let host = message.url.host_str().unwrap_or_default().to_owned();
    let posted = post(message).await;
    let Some(reason) = problem(&posted) else {
        return Ok(event_deliveries::finish(&db, &delivery).await?);
    };
    tracing::warn!(host, reason, "a webhook was not received");
    if !may_work_later(&posted) {
        event_deliveries::finish(&db, &delivery).await?;
    }
    Ok(())
}

/// Plans the next attempt before this one, so that a sudden stop loses nothing. `None` if there is
/// nothing to send any more: whatever gave the right or the reason for it is checked again here.
async fn begin(
    db: &SqlitePool,
    modules: &[Module],
    delivery: &Delivery,
    clock: impl Fn() -> i64,
) -> anyhow::Result<Option<Message>> {
    let mut tx = begin_write(db).await?;
    // Only after the wait for the lock.
    let now = clock();
    let Some(attempts) = event_deliveries::attempts_if_due(&mut *tx, delivery, now).await? else {
        return Ok(None);
    };
    let id = &delivery.subscription_id;
    let subscription = event_subscriptions::find_active(&mut *tx, id, now).await?;
    let message = match subscription {
        Some(subscription) => {
            let (user_id, grant_id) = (&subscription.user_id, &subscription.grant_id);
            let allowed = access::allowed_kinds(&mut *tx, user_id, grant_id, modules, now).await?;
            let item_id = &delivery.item_id;
            let item = open::find_open(&mut tx, user_id, &allowed, now, item_id).await?;
            let recipient = Recipient::of(&subscription, now);
            recipient
                .zip(item)
                .map(|(recipient, item)| recipient.item_created(&item, now))
        }
        None => None,
    };
    match &message {
        Some(_) => {
            let next = next_attempt(attempts, now);
            event_deliveries::count_attempt(&mut *tx, delivery, next).await?;
        }
        None => event_deliveries::finish(&mut *tx, delivery).await?,
    }
    tx.commit().await?;
    Ok(message)
}

/// `None` if the attempt that comes after `before` others is the last one.
fn next_attempt(before: i64, now: i64) -> Option<i64> {
    (before + 1 < MAX_ATTEMPTS).then(|| now + (FIRST_PAUSE << before))
}

fn may_work_later(posted: &Posted) -> bool {
    match posted {
        Ok(answer) => {
            let status = answer.status;
            status.is_server_error()
                || status == StatusCode::REQUEST_TIMEOUT
                || status == StatusCode::TOO_EARLY
                || status == StatusCode::TOO_MANY_REQUESTS
        }
        Err(failure) => matches!(failure, Failure::Unreachable | Failure::Timeout),
    }
}

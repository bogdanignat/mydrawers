use std::time::Duration;

use sqlx::SqlitePool;
use tokio::{select, sync::watch, time::sleep};

use super::round;
use crate::{config::Module, db::now, outbound::webhook::Post};

const PAUSE: Duration = Duration::from_secs(15);

/// Runs one round after another until `stopping` changes.
pub async fn run(
    db: SqlitePool,
    post: Post,
    modules: Vec<Module>,
    mut stopping: watch::Receiver<bool>,
) {
    loop {
        let more = round::run(&db, &post, &modules, now).await;
        let more = more.unwrap_or_else(|error| {
            tracing::error!("a round of webhooks failed: {error:#}");
            false
        });
        let pause = if more { Duration::ZERO } else { PAUSE };
        select! {
            biased;
            _ = stopping.changed() => return,
            () = sleep(pause) => {}
        }
    }
}

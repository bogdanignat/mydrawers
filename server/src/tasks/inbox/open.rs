//! The items that apps still have to be told about, from tasks and from drawers. Only of the kinds that
//! the app may read.

use sqlx::SqliteConnection;

use super::Kind;
pub use crate::tasks::repository::inbox::Notice;
use crate::{
    drawers::reminders as due_items, repo::event_subscriptions::Subscription,
    tasks::repository::inbox,
};

/// Those that came after the subscription and have no delivery for it yet.
pub async fn unsent(
    tx: &mut SqliteConnection,
    subscription: &Subscription,
    allowed: &[Kind],
    now: i64,
) -> sqlx::Result<Vec<Notice>> {
    let mut items = inbox::unsent(&mut *tx, subscription, allowed, now).await?;
    if allowed.contains(&Kind::DrawerDue) {
        items.extend(due_items::unsent(tx, subscription, now).await?);
    }
    Ok(items)
}

/// `None` if there is no longer a reason to tell the user.
pub async fn find_open(
    tx: &mut SqliteConnection,
    user_id: &str,
    allowed: &[Kind],
    now: i64,
    id: &str,
) -> sqlx::Result<Option<Notice>> {
    let item = inbox::find_open(&mut *tx, user_id, allowed, now, id).await?;
    if item.is_some() || !allowed.contains(&Kind::DrawerDue) {
        return Ok(item);
    }
    due_items::find_open(tx, user_id, now, id).await
}

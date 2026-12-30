//! What admins change on the accounts of the family.

use sqlx::SqlitePool;

use super::extract::AdminUser;
use crate::{
    db,
    repo::{
        mcp_tokens, members, oauth_grants, sessions,
        users::{self, Role},
    },
};

pub enum Change {
    Role(Role),
    /// Also ends the sessions, disconnects the apps and leaves the drawers that others have shared with
    /// this member. `Enable` does not bring them back.
    Disable,
    Enable,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The one who asks is no longer an active admin.
    NotAdmin,
    UnknownMember,
    LastAdmin,
}

pub async fn change(
    db: &SqlitePool,
    AdminUser(admin): &AdminUser,
    id: &str,
    change: Change,
) -> sqlx::Result<Result<(), Refusal>> {
    let mut tx = db::begin_write(db).await?;
    // They may have been disabled or demoted since the request was let in.
    if !users::is_active_admin(&mut *tx, &admin.id).await? {
        return Ok(Err(Refusal::NotAdmin));
    }
    let found = match change {
        Change::Role(role) => members::set_role(&mut *tx, id, role).await?,
        Change::Enable => members::enable(&mut *tx, id).await?,
        Change::Disable => {
            sessions::delete_for_user(&mut *tx, id).await?;
            mcp_tokens::revoke_all(&mut *tx, id).await?;
            oauth_grants::revoke_all(&mut *tx, id).await?;
            members::leave_drawers(&mut tx, id).await?;
            members::disable(&mut *tx, id).await?
        }
    };
    if !found {
        return Ok(Err(Refusal::UnknownMember));
    }
    // Leaving without a commit undoes the change.
    if !members::any_active_admin(&mut *tx).await? {
        return Ok(Err(Refusal::LastAdmin));
    }
    tx.commit().await?;
    Ok(Ok(()))
}

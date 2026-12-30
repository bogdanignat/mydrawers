//! Links with which an app adds one file to an item, without sending its content through MCP. A link
//! gives nothing by itself: what the app may do is checked again when it is used.

use sqlx::SqlitePool;

use super::{MAX_FILE_BYTES, Via, check_place, upload::file_name};
use crate::{
    actor::{ActorKind, begin_write},
    auth::credential::Credential,
    db::now,
    drawers::{
        Error, Result, access, invalid,
        model::Actor,
        repository::upload_links::{self, UploadLink},
    },
    repo::members,
    secret::{Secret, token_hash},
};

const PREFIX: &str = "mdu_";
const LIFETIME: i64 = 10 * 60;
const MAX_UNUSED: i64 = 20;

/// Returns the token of the link and when it expires. `credential` must be the one with which the actor
/// has asked.
pub async fn create(
    db: &SqlitePool,
    actor: &Actor,
    credential: &Credential,
    drawer_id: &str,
    item_id: &str,
    raw_name: &str,
    size_bytes: i64,
) -> Result<(Secret, i64)> {
    if !(1..=MAX_FILE_BYTES as i64).contains(&size_bytes) {
        return Err(invalid("A file must have between 1 byte and 25 MB."));
    }
    let token = Secret::random(PREFIX).map_err(anyhow::Error::from)?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    check_place(&mut tx, &actor, drawer_id, item_id).await?;
    let now = now();
    upload_links::delete_expired(&mut *tx, now).await?;
    if upload_links::count(&mut *tx, &actor.user.id).await? >= MAX_UNUSED {
        return Err(invalid(
            "There are already 20 upload links that were not used. Use them, or wait 10 minutes until \
             they expire.",
        ));
    }
    let (grant_id, token_id) = match credential {
        Credential::Grant(id) => (Some(id.clone()), None),
        Credential::Token(id) => (None, Some(id.clone())),
    };
    let link = UploadLink {
        item_id: item_id.to_owned(),
        user_id: actor.user.id,
        grant_id,
        token_id,
        label: actor.label,
        name: file_name(raw_name),
        size_bytes,
    };
    let expires_at = now + LIFETIME;
    upload_links::insert(&mut *tx, token_hash(token.expose()), &link, expires_at).await?;
    tx.commit().await?;
    Ok((token, expires_at))
}

/// What a used link allows: one file, of this name and size.
pub struct Ticket {
    pub actor: Actor,
    pub credential: Credential,
    pub drawer_id: String,
    pub item_id: String,
    pub name: String,
    pub size_bytes: usize,
}

/// A link that was there when it was looked up, and is not used up yet.
pub struct Found {
    token_hash: Vec<u8>,
}

/// `None` if there is no such link.
pub async fn find(db: &SqlitePool, token: &str) -> Result<Option<Found>> {
    let has_form = token.strip_prefix(PREFIX).and_then(Secret::parse).is_some();
    if !has_form {
        return Ok(None);
    }
    let token_hash = token_hash(token);
    let exists = upload_links::exists(db, &token_hash, now()).await?;
    Ok(exists.then_some(Found { token_hash }))
}

impl Found {
    /// Uses the link up, also if its app may no longer add the file. `None` if another request was first.
    ///
    /// `take` needs the write lock, even to find nothing, and a stranger can invent tokens of the right
    /// form: `find` keeps them away from it.
    pub async fn redeem(self, db: &SqlitePool) -> Result<Option<Ticket>> {
        match upload_links::take(db, self.token_hash, now()).await? {
            Some(link) => Ok(Some(check(db, link).await?)),
            None => Ok(None),
        }
    }
}

async fn check(db: &SqlitePool, link: UploadLink) -> Result<Ticket> {
    let credential = match (link.grant_id, link.token_id) {
        (Some(id), None) => Credential::Grant(id),
        (None, Some(id)) => Credential::Token(id),
        _ => return Err(Error::Forbidden),
    };
    let mut tx = db.begin().await?;
    let user = members::find_active(&mut *tx, &link.user_id).await?;
    let actor = Actor {
        user: user.ok_or(Error::Forbidden)?,
        kind: ActorKind::Mcp,
        label: link.label,
    };
    let via = Via::App(&credential);
    if !via.is_still_allowed(&mut tx, &actor.user.id).await? {
        return Err(Error::Forbidden);
    }
    let item = access::find_item(&mut *tx, &actor, &link.item_id).await?;
    Ok(Ticket {
        actor,
        credential,
        drawer_id: item.drawer_id,
        item_id: item.id,
        name: link.name,
        size_bytes: link.size_bytes as usize,
    })
}

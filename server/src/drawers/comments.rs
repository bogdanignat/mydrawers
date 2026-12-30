//! What those who see an item write to each other about it. Whoever sees the item may read and add
//! comments; only their author and the owner of the drawer may delete them, and that is final. They do not
//! raise the version of the item, so that nobody's change of it is refused because of a comment.

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Error, Result, access, invalid,
    model::{Actor, Comment, CommentPage, Drawer},
    repository::comments,
};
use crate::{actor::begin_write, notes::cursor::Cursor};

const MAX_COMMENTS_PER_ITEM: i64 = 200;
const MAX_CHARS: usize = 4000;
const DEFAULT_PAGE: u32 = 20;
const MAX_PAGE: u32 = 50;

/// The newest first, at most `MAX_PAGE`.
pub async fn list(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    cursor: Option<&Cursor>,
    limit: Option<u32>,
) -> Result<CommentPage> {
    let limit = limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    // One transaction, so the drawer cannot become private between the queries.
    let mut tx = db.begin().await?;
    let drawer = find_place(&mut tx, actor, drawer_id, item_id).await?;
    let total = comments::count(&mut *tx, item_id).await?;
    // One more than asked for, to know if there is another page.
    let mut found = comments::newest(&mut *tx, item_id, cursor, limit + 1).await?;
    let more = found.len() > limit as usize;
    found.truncate(limit as usize);
    let next = found.last().filter(|_| more).map(|last| Cursor {
        // A comment never changes.
        updated_at: last.created_at,
        id: last.id.clone(),
    });
    let comments = found.into_iter();
    Ok(CommentPage {
        comments: comments
            .map(|comment| shown(actor, &drawer, comment))
            .collect(),
        total,
        next,
    })
}

pub async fn add(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    text: &str,
) -> Result<Comment> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let drawer = find_place(&mut tx, &actor, drawer_id, item_id).await?;
    let id = comments::insert(&mut *tx, &actor, item_id, &valid_text(text)?).await?;
    if comments::count(&mut *tx, item_id).await? > MAX_COMMENTS_PER_ITEM {
        return Err(invalid("An item can have at most 200 comments."));
    }
    let added = find(&mut tx, item_id, &id).await?;
    tx.commit().await?;
    Ok(shown(&actor, &drawer, added))
}

/// For good.
pub async fn delete(
    db: &SqlitePool,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
    id: &str,
) -> Result<()> {
    let (mut tx, actor) = begin_write(db, actor).await?;
    let drawer = find_place(&mut tx, &actor, drawer_id, item_id).await?;
    let comment = find(&mut tx, item_id, id).await?;
    if !may_delete(&actor, &drawer, &comment) {
        return Err(Error::Forbidden);
    }
    comments::delete(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(())
}

/// By the id of the user: his name is not unique, and he can write through several apps.
fn may_delete(actor: &Actor, drawer: &Drawer, comment: &Comment) -> bool {
    [&comment.author.user_id, &drawer.owner_id].contains(&&actor.user.id)
}

fn shown(actor: &Actor, drawer: &Drawer, comment: Comment) -> Comment {
    Comment {
        can_delete: may_delete(actor, drawer, &comment),
        ..comment
    }
}

/// The drawer, if the actor sees the item and it is in this drawer.
async fn find_place(
    tx: &mut SqliteConnection,
    actor: &Actor,
    drawer_id: &str,
    item_id: &str,
) -> Result<Drawer> {
    let drawer = access::find_drawer(&mut *tx, actor, drawer_id).await?;
    access::find_item_in(tx, actor, drawer_id, item_id).await?;
    Ok(drawer)
}

async fn find(tx: &mut SqliteConnection, item_id: &str, id: &str) -> Result<Comment> {
    let comment = comments::find(tx, item_id, id).await?;
    comment.ok_or(Error::NotFound("comment"))
}

fn valid_text(raw: &str) -> Result<String> {
    // Browsers send every line break as CRLF, which must not count twice.
    let text = raw.replace("\r\n", "\n");
    let text = text.trim();
    match text.chars().count() {
        1..=MAX_CHARS => Ok(text.to_owned()),
        _ => Err(invalid(
            "A comment must have between 1 and 4000 characters.",
        )),
    }
}

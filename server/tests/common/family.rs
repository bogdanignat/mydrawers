//! Three users of the notes module: an owner of notes, another member and an admin.

use mydrawers::{
    notes::{
        Error, Result,
        model::{Actor, ActorKind, NewNote, Note, NoteUpdate, Visibility},
        service,
    },
    repo::users::{self, Role, User},
};
use sqlx::SqlitePool;

use super::TestApp;

pub struct Family {
    pub app: TestApp,
    pub owner: Actor,
    pub member: Actor,
    pub admin: Actor,
}

impl Family {
    pub async fn new() -> Self {
        let app = TestApp::without_users(&[]).await;
        Self {
            owner: actor(&app.state.db, "Ana", Role::Member).await,
            member: actor(&app.state.db, "Ion", Role::Member).await,
            admin: actor(&app.state.db, "Maria", Role::Admin).await,
            app,
        }
    }

    pub fn db(&self) -> &SqlitePool {
        &self.app.state.db
    }

    /// A note of the owner.
    pub async fn note(&self, title: &str, content: &str, visibility: Visibility) -> Note {
        let note = new_note(title, content, visibility);
        service::create(self.db(), &self.owner, note).await.unwrap()
    }

    /// Replaces the whole content of the note's current version.
    pub async fn write(&self, actor: &Actor, id: &str, content: &str) -> Result<Note> {
        let version = service::read(self.db(), actor, id).await?.info.version;
        service::update(self.db(), actor, id, version, whole(content)).await
    }
}

async fn actor(db: &SqlitePool, name: &str, role: Role) -> Actor {
    let email = format!("{}@example.com", name.to_lowercase());
    let id = users::insert(db, &email, name, role, Some("hash"), None);
    let id = id.await.unwrap();
    Actor {
        user: User {
            id,
            email,
            name: name.to_owned(),
            role,
        },
        kind: ActorKind::User,
        label: name.to_owned(),
    }
}

/// The same user through an MCP client.
pub fn through_mcp(actor: &Actor) -> Actor {
    Actor {
        kind: ActorKind::Mcp,
        label: "Assistant".to_owned(),
        ..actor.clone()
    }
}

pub fn new_note(title: &str, content: &str, visibility: Visibility) -> NewNote {
    NewNote {
        title: title.to_owned(),
        content_md: content.to_owned(),
        folder_id: None,
        visibility,
        tags: Vec::new(),
    }
}

pub fn whole(content: &str) -> NoteUpdate {
    use mydrawers::notes::model::ContentUpdate::Whole;
    NoteUpdate {
        content: Some(Whole(content.to_owned())),
        ..NoteUpdate::default()
    }
}

pub fn outcome<T>(result: Result<T>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(Error::NotFound) => "not found",
        Err(Error::Forbidden) => "forbidden",
        Err(Error::Conflict { .. }) => "conflict",
        Err(Error::TextNotFound) => "text not found",
        Err(Error::TextNotUnique) => "text not unique",
        Err(Error::Invalid(_)) => "invalid",
        Err(Error::Internal(error)) => panic!("{error:?}"),
    }
}

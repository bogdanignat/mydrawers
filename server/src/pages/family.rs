//! Members and invitations, for admins.

use askama::Template;
use axum::{
    extract::{Form, State, rejection::FormRejection},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

use super::{Segments, render, shell::Shell};
use crate::{
    AppState,
    auth::{
        extract::AdminUser,
        invite,
        member::{self, Change, Refusal},
    },
    config::Module,
    error::AppError,
    repo::{
        invites::InviteInfo,
        members::{self, Member},
        users::Role,
    },
};

const PATH: &str = "/family";
const ROLES: &[(&str, &str)] = &[("member", "Member"), ("admin", "Admin")];

#[derive(Template)]
#[template(path = "settings/family.html")]
struct FamilyPage<'a> {
    shell: Shell,
    members: Vec<Member>,
    /// Neither accepted nor revoked.
    invites: Vec<InviteInfo>,
    modules: Vec<&'static str>,
    /// What was typed in the form of a new invitation.
    email: &'a str,
    role: Role,
    error: Option<&'a str>,
}

impl FamilyPage<'_> {
    fn is_only_admin(&self, member: &Member) -> bool {
        let is_active = |one: &&Member| one.user.role == Role::Admin && one.disabled_at.is_none();
        is_active(&member) && self.members.iter().filter(is_active).count() == 1
    }
}

#[derive(Template)]
#[template(path = "settings/invite_created.html")]
struct InviteCreatedPage<'a> {
    shell: Shell,
    email: &'a str,
    link: String,
}

#[derive(Deserialize)]
pub struct InviteForm {
    email: String,
    role: Role,
}

#[derive(Deserialize)]
pub struct RoleForm {
    role: Role,
}

pub async fn show(State(state): State<AppState>, admin: AdminUser) -> Result<Response, AppError> {
    page(&state, &admin, "", Role::Member, None).await
}

/// The link is only in this response: the database has just its hash.
pub async fn invite(
    State(state): State<AppState>,
    admin: AdminUser,
    form: Result<Form<InviteForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(InviteForm { email, role }) = form?;
    // Loaded first: a failure after the invitation is created would lose its link.
    let shell = Shell::open(&state, &admin.0, PATH).await?;
    match invite::create(&state.db, &admin, &email, role).await? {
        Ok(token) => render(&InviteCreatedPage {
            shell,
            email: &email,
            link: format!("{}/invite/{}", state.config.public_url, token.expose()),
        }),
        Err(invite::Refusal::NotAdmin) => Err(AppError::Forbidden),
        Err(invite::Refusal::Invalid(error)) => {
            let page = page(&state, &admin, &email, role, Some(error)).await?;
            Ok((StatusCode::UNPROCESSABLE_ENTITY, page).into_response())
        }
    }
}

pub async fn revoke_invite(
    State(state): State<AppState>,
    admin: AdminUser,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    match invite::revoke(&state.db, &admin, &id).await? {
        Ok(true) => Ok(Redirect::to(PATH).into_response()),
        Ok(false) => Err(AppError::NotFound),
        Err(_) => Err(AppError::Forbidden),
    }
}

pub async fn set_role(
    State(state): State<AppState>,
    admin: AdminUser,
    Segments(id): Segments<String>,
    form: Result<Form<RoleForm>, FormRejection>,
) -> Result<Response, AppError> {
    let Form(RoleForm { role }) = form?;
    change(&state, &admin, &id, Change::Role(role)).await
}

pub async fn disable(
    State(state): State<AppState>,
    admin: AdminUser,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    change(&state, &admin, &id, Change::Disable).await
}

pub async fn enable(
    State(state): State<AppState>,
    admin: AdminUser,
    Segments(id): Segments<String>,
) -> Result<Response, AppError> {
    change(&state, &admin, &id, Change::Enable).await
}

async fn change(
    state: &AppState,
    admin: &AdminUser,
    id: &str,
    change: Change,
) -> Result<Response, AppError> {
    match member::change(&state.db, admin, id, change).await? {
        // After changing themselves they may no longer see this page.
        Ok(()) if id == admin.0.id => Ok(Redirect::to("/").into_response()),
        Ok(()) => Ok(Redirect::to(PATH).into_response()),
        Err(Refusal::NotAdmin) => Err(AppError::Forbidden),
        Err(Refusal::UnknownMember) => Err(AppError::NotFound),
        Err(Refusal::LastAdmin) => {
            let error = Some("There must be at least one active admin.");
            let page = page(state, admin, "", Role::Member, error).await?;
            Ok((StatusCode::CONFLICT, page).into_response())
        }
    }
}

async fn page(
    state: &AppState,
    AdminUser(admin): &AdminUser,
    email: &str,
    role: Role,
    error: Option<&str>,
) -> Result<Response, AppError> {
    let mut invites = invite::list(&state.db).await?;
    invites.retain(|invite| invite.accepted_at.is_none() && invite.revoked_at.is_none());
    let modules = state.config.modules.iter().map(|module| match module {
        Module::Notes => "Notes",
    });
    render(&FamilyPage {
        shell: Shell::open(state, admin, PATH).await?,
        members: members::list(&state.db).await?,
        invites,
        modules: modules.collect(),
        email,
        role,
        error,
    })
}

use axum::{
    http::{StatusCode, header},
    response::Response,
};
use mydrawers::{
    auth::{
        bearer,
        extract::AdminUser,
        invite,
        member::{Change, Refusal, change},
    },
    drawers::{model::Visibility::Private, service},
    repo::users::Role,
};

use crate::{
    common::{drawers::share_with, location, mcp, text},
    drawers::books,
    site::Site,
};

const ACTIVE_ADMINS: &str =
    "SELECT COUNT(*) FROM users WHERE role = 'admin' AND disabled_at IS NULL";
const SEE_OTHER: StatusCode = StatusCode::SEE_OTHER;
const DEMOTE: &[(&str, &str)] = &[("role", "member")];
const PROMOTE: &[(&str, &str)] = &[("role", "admin")];

/// The status, and where a redirect leads.
fn outcome(response: &Response) -> (StatusCode, String) {
    let target = match response.status() {
        SEE_OTHER => location(response),
        _ => "",
    };
    (response.status(), target.to_owned())
}

fn member_path(id: &str, action: &str) -> String {
    format!("/family/members/{id}/{action}")
}

#[tokio::test]
async fn invitation_link_is_shown_only_in_the_response_that_creates_it() {
    let site = Site::new().await;
    let fields = [("email", "New@example.com"), ("role", "member")];
    let created = site.post("/family/invites", &site.admin, &fields).await;
    assert_eq!(created.status(), StatusCode::OK);
    assert_eq!(created.headers()[header::CACHE_CONTROL], "no-store");
    for name in [header::LOCATION, header::SET_COOKIE] {
        assert!(!created.headers().contains_key(name));
    }
    let page = text(created).await;
    let link = page.split("<code id=\"invitation\">").nth(1).unwrap();
    let link = link.split('<').next().unwrap();
    assert_eq!(page.matches(link).count(), 1);
    let path = link.strip_prefix("http://localhost:8080").unwrap();
    assert!(site.page(path, "").await.contains("new@example.com"));

    let list = site.page("/family", &site.admin).await;
    assert!(list.contains("new@example.com"));
    assert!(!list.contains(path.strip_prefix("/invite/").unwrap()));

    let revoke = list.split("action=\"/family/invites/").nth(1).unwrap();
    let revoke = revoke.split('"').next().unwrap();
    let revoke = format!("/family/invites/{revoke}");
    assert_eq!(site.submit(&revoke, &site.admin, &[]).await, "/family");
    assert_eq!(site.get(path, "").await.status(), StatusCode::NOT_FOUND);
    let list = site.page("/family", &site.admin).await;
    assert!(!list.contains("new@example.com"));
    let again = site.post(&revoke, &site.admin, &[]).await;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn refused_invitation_keeps_what_was_typed() {
    let site = Site::new().await;
    let fields = [("email", "ion@example.com"), ("role", "admin")];
    let refused = site.post("/family/invites", &site.admin, &fields).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let page = text(refused).await;
    assert!(page.contains("There is already an account with this email."));
    assert!(page.contains("value=\"ion@example.com\""));
    assert!(page.contains("value=\"admin\" selected"));
    let unknown = [("email", "x@example.com"), ("role", "owner")];
    let unknown = site.post("/family/invites", &site.admin, &unknown).await;
    assert_eq!(unknown.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn former_admin_does_not_see_the_family() {
    for lose in [
        "UPDATE users SET role = 'member'",
        "UPDATE users SET disabled_at = 1",
    ] {
        let site = Site::new().await;
        let app = &site.family.app;
        let maria = AdminUser(site.family.admin.user.clone());
        let created = invite::create(site.family.db(), &maria, "open@example.com", Role::Member);
        created.await.unwrap().unwrap();
        let id: String = sqlx::query_scalar("SELECT id FROM invites")
            .fetch_one(site.family.db())
            .await
            .unwrap();
        let revoke = format!("/family/invites/{id}/revoke");
        let new = [("email", "new@example.com"), ("role", "admin")];
        let invalid = [("email", "new"), ("role", "admin")];
        for (path, fields) in [
            ("/family/invites", &new[..]),
            ("/family/invites", &invalid),
            (&revoke, &[]),
        ] {
            let refused = app.post_overtaken(&site.admin, path, fields, lose).await;
            // On a slow machine, a disabled admin may already be signed out.
            let is_refused = refused.status() == StatusCode::FORBIDDEN
                || location(&refused).starts_with("/login");
            assert!(is_refused, "{path}: {lose}: {}", refused.status());
            assert!(!text(refused).await.contains("@example.com"), "{path}");
            app.execute("UPDATE users SET disabled_at = NULL").await;
            app.execute("UPDATE users SET role = 'admin' WHERE name = 'Maria'")
                .await;
        }
        let open = "SELECT COUNT(*) FROM invites WHERE revoked_at IS NULL";
        assert_eq!(app.number(open).await, 1);
    }
}

#[tokio::test]
async fn deactivation_ends_sessions_tokens_and_shares_for_good() {
    let site = Site::new().await;
    let db = site.family.db();
    let id = &site.family.member.user.id;
    let token = mcp::token(db, id, "notes:read").await;
    let (drawer, _) = books(&site, Private, "shelf").await;
    share_with(&site.family, &drawer.id, &[&site.family.member]).await;
    let sees = async || {
        service::read(db, &site.family.member, &drawer.id)
            .await
            .is_ok()
    };
    assert!(sees().await);
    site.page("/", &site.member).await;

    let path = member_path(id, "disable");
    assert_eq!(site.submit(&path, &site.admin, &[]).await, "/family");
    let home = site.get("/", &site.member).await;
    assert_eq!(home.status(), StatusCode::SEE_OTHER);
    assert!(bearer::identify(db, &token).await.unwrap().is_none());

    let path = member_path(id, "enable");
    assert_eq!(site.submit(&path, &site.admin, &[]).await, "/family");
    // Neither the token, the old session nor the drawer comes back.
    assert!(!sees().await);
    assert!(bearer::identify(db, &token).await.unwrap().is_none());
    let home = site.get("/", &site.member).await;
    assert_eq!(home.status(), StatusCode::SEE_OTHER);
    site.page("/", &site.owner).await;
}

#[tokio::test]
async fn last_active_admin_stays() {
    let site = Site::new().await;
    let admin = &site.family.admin.user.id;
    let page = site.page("/family", &site.admin).await;
    assert!(!page.contains(&member_path(admin, "role")));

    // A disabled admin does not count.
    let other = &site.family.member.user.id;
    site.submit(&member_path(other, "role"), &site.admin, PROMOTE)
        .await;
    site.submit(&member_path(other, "disable"), &site.admin, &[])
        .await;
    for (action, fields) in [("role", DEMOTE), ("disable", &[])] {
        let path = member_path(admin, action);
        let refused = site.post(&path, &site.admin, fields).await;
        assert_eq!(refused.status(), StatusCode::CONFLICT, "{action}");
        let page = text(refused).await;
        assert!(page.contains("There must be at least one active admin."));
        // Neither the account nor its session was touched.
        site.page("/family", &site.admin).await;
    }

    site.submit(&member_path(other, "enable"), &site.admin, &[])
        .await;
    let path = member_path(admin, "role");
    assert_eq!(site.submit(&path, &site.admin, DEMOTE).await, "/");
    let family = site.get("/family", &site.admin).await;
    assert_eq!(family.status(), StatusCode::FORBIDDEN);
    assert_eq!(site.family.app.number(ACTIVE_ADMINS).await, 1);
}

#[tokio::test]
async fn parallel_requests_leave_an_active_admin() {
    for (action, fields) in [("role", DEMOTE), ("disable", &[])] {
        // Each admin against themselves, then against the other one.
        for crossed in [false, true] {
            let site = Site::new().await;
            let [maria, ion] = [&site.family.admin.user.id, &site.family.member.user.id];
            site.submit(&member_path(ion, "role"), &site.admin, PROMOTE)
                .await;
            let [first, second] = if crossed { [ion, maria] } else { [maria, ion] };
            let [first, second] = [first, second].map(|id| member_path(id, action));
            let (first, second) = tokio::join!(
                site.post(&first, &site.admin, fields),
                site.post(&second, &site.member, fields),
            );
            let changed = (SEE_OTHER, if crossed { "/family" } else { "/" }.to_owned());
            let mut outcomes = [outcome(&first), outcome(&second)];
            outcomes.sort_by_key(|outcome| *outcome != changed);
            let [won, lost] = outcomes;
            assert_eq!(won, changed, "{action}");
            let expected: &[_] = match (crossed, action) {
                (false, _) => &[(StatusCode::CONFLICT, "")],
                (true, "role") => &[(StatusCode::FORBIDDEN, "")],
                // Their session may have ended before or after they were let in.
                _ => &[(StatusCode::FORBIDDEN, ""), (SEE_OTHER, "/login")],
            };
            let (status, target) = &lost;
            assert!(expected.contains(&(*status, target)), "{action}: {lost:?}");
            assert_eq!(site.family.app.number(ACTIVE_ADMINS).await, 1);
        }
    }
}

#[tokio::test]
async fn the_admin_is_checked_again_when_the_change_is_made() {
    let site = Site::new().await;
    let family = &site.family;
    let [admin, other] = [&family.admin.user, &family.member.user];
    let maria = AdminUser(admin.clone());
    let ask = |id, wanted| change(family.db(), &maria, id, wanted);
    let promoted = ask(&other.id, Change::Role(Role::Admin)).await;
    assert_eq!(promoted.unwrap(), Ok(()));
    let demoted = ask(&admin.id, Change::Role(Role::Member)).await;
    assert_eq!(demoted.unwrap(), Ok(()));
    // `maria` is what the request was let in with, before the demotion.
    for wanted in [Change::Role(Role::Admin), Change::Enable, Change::Disable] {
        let refused = ask(&admin.id, wanted).await.unwrap();
        assert_eq!(refused, Err(Refusal::NotAdmin));
    }
    let ion = AdminUser(other.clone());
    let unknown = change(family.db(), &ion, "x", Change::Disable).await;
    assert_eq!(unknown.unwrap(), Err(Refusal::UnknownMember));
}

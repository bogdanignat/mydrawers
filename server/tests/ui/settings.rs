//! Who gets in the settings, and that they show what people typed as text.

use axum::http::{StatusCode, header};
use mydrawers::auth::{mcp_token, scopes::Scopes};

use crate::{
    common::{TestApp, form, location, text},
    markup::{HOSTILE, assert_clean},
    site::Site,
};

const PAGES: [&str; 3] = ["/connect", "/family", "/account"];
type Form = (String, Vec<(&'static str, &'static str)>);

/// Every form of the admins, aimed at the user `id`.
fn admin_forms(id: &str) -> Vec<Form> {
    let invite = vec![("email", "new@example.com"), ("role", "admin")];
    vec![
        ("/family/invites".to_owned(), invite),
        ("/family/invites/x/revoke".to_owned(), vec![]),
        (
            format!("/family/members/{id}/role"),
            vec![("role", "admin")],
        ),
        (format!("/family/members/{id}/disable"), vec![]),
        (format!("/family/members/{id}/enable"), vec![]),
    ]
}

fn own_forms() -> Vec<Form> {
    let token = vec![("name", "Laptop"), ("notes", "read"), ("lifetime", "30")];
    vec![
        ("/connect/apps/x/disconnect".to_owned(), vec![]),
        ("/connect/tokens".to_owned(), token),
        ("/connect/tokens/x/revoke".to_owned(), vec![]),
        ("/account/name".to_owned(), vec![("name", "Changed")]),
        (
            "/account/password".to_owned(),
            vec![("current", "x"), ("new", "a new long password")],
        ),
    ]
}

async fn assert_nothing_changed(site: &Site) {
    let changes = "SELECT (SELECT COUNT(*) FROM invites) + (SELECT COUNT(*) FROM mcp_tokens)
                        + (SELECT COUNT(*) FROM users WHERE disabled_at IS NOT NULL
                              OR name = 'Changed' OR (role = 'admin' AND name <> 'Maria'))";
    assert_eq!(site.family.app.number(changes).await, 0);
}

#[tokio::test]
async fn anonymous_visitors_are_sent_to_sign_in() {
    let site = Site::new().await;
    for path in PAGES {
        let response = site.get(path, "").await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        let login = format!("/login?next=%2F{}", &path[1..]);
        assert_eq!(location(&response), login);
    }
    let forms = [admin_forms(&site.family.member.user.id), own_forms()].concat();
    for (path, fields) in forms {
        assert_eq!(site.submit(&path, "", &fields).await, "/login", "{path}");
    }
    assert_nothing_changed(&site).await;
}

#[tokio::test]
async fn members_cannot_manage_the_family() {
    let site = Site::new().await;
    let family = site.get("/family", &site.member).await;
    assert_eq!(family.status(), StatusCode::FORBIDDEN);
    assert!(!text(family).await.contains("maria@example.com"));
    for (path, fields) in admin_forms(&site.family.member.user.id) {
        // The refusal does not depend on the form.
        for fields in [fields, vec![]] {
            let response = site.post(&path, &site.member, &fields).await;
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        }
    }
    assert_nothing_changed(&site).await;
}

#[tokio::test]
async fn only_forms_of_the_own_pages_change_anything() {
    let site = Site::new().await;
    let forms = [admin_forms(&site.family.member.user.id), own_forms()].concat();
    for (path, fields) in forms {
        let mut request = form(&path, &fields);
        let headers = request.headers_mut();
        headers.insert(header::COOKIE, site.admin.parse().unwrap());
        headers.insert("sec-fetch-site", "cross-site".parse().unwrap());
        let response = site.family.app.send(request).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        let response = site.get(&path, &site.admin).await;
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED, "{path}");
    }
    assert_nothing_changed(&site).await;
}

#[tokio::test]
async fn settings_do_not_need_the_notes_module() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "tasks")]).await;
    let session = app.session().await;
    let create = async |module| {
        let fields = [("name", "Laptop"), (module, "read"), ("lifetime", "30")];
        let created = app.post_as(&session, "/connect/tokens", &fields).await;
        created.status()
    };
    assert_eq!(create("notes").await, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(create("tasks").await, StatusCode::OK);
    for path in ["/", "/connect", "/family", "/account"] {
        let response = app.get(path, &session).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn staying_up_to_date_is_explained_only_with_tasks() {
    for (modules, explained) in [("tasks", true), ("notes,tasks", true), ("notes", false)] {
        let app = TestApp::with(&[("MYDRAWERS_MODULES", modules)]).await;
        let page = text(app.get("/connect", &app.session().await).await).await;
        assert_eq!(page.contains("Stay up to date"), explained, "{modules}");
        assert_clean(modules, &page);
    }
}

#[tokio::test]
async fn hostile_text_is_shown_as_text() {
    let site = Site::new().await;
    let db = site.family.db();
    let admin = &site.family.admin.user.id;
    let client = "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
                  VALUES ('c', 'dcr', 'App', '[]', 0)";
    site.family.app.execute(client).await;
    for (sql, id) in [
        ("UPDATE users SET name = ?", None),
        (
            "INSERT INTO invites (id, email, role, token_hash, invited_by, expires_at, created_at)
             VALUES ('i', ?, 'member', x'00', ?, unixepoch() + 60, unixepoch())",
            Some(admin),
        ),
        (
            "INSERT INTO oauth_grants (id, client_name, user_id, client_id, scopes, created_at)
             VALUES ('g', ?, ?, 'c', 'notes:read', 0)",
            Some(admin),
        ),
    ] {
        let mut query = sqlx::query(sql).bind(HOSTILE);
        if let Some(id) = id {
            query = query.bind(id);
        }
        query.execute(db).await.unwrap();
    }
    let refresh =
        "INSERT INTO oauth_tokens (token_hash, grant_id, kind, scopes, created_at, expires_at)
                   VALUES (x'00', 'g', 'refresh', '', 0, unixepoch() + 60)";
    site.family.app.execute(refresh).await;
    let connect = site.page("/connect", &site.admin).await;
    assert!(connect.contains("/connect/apps/g/disconnect"));
    let scopes = Scopes::parse("notes:read").unwrap();
    let created = mcp_token::create(db, admin, HOSTILE, &scopes, None);
    created.await.unwrap();

    for path in PAGES {
        let page = site.page(path, &site.admin).await;
        assert!(page.contains("&#60;script&#62;"), "{path}");
        assert_clean(path, &page);
    }
    let token = |name| [("name", name), ("notes", "read"), ("lifetime", "never")];
    for (path, fields, status) in [
        ("/connect/tokens", token(HOSTILE).to_vec(), StatusCode::OK),
        (
            "/connect/tokens",
            [&token("")[1..], &[("name", " ")]].concat(),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "/family/invites",
            vec![("email", HOSTILE), ("role", "admin")],
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "/family/invites",
            vec![("email", "a'&`b@example.com"), ("role", "admin")],
            StatusCode::OK,
        ),
        (
            "/account/password",
            vec![("current", HOSTILE), ("new", "x")],
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let response = site.post(path, &site.admin, &fields).await;
        assert_eq!(response.status(), status, "{path}");
        assert_clean(path, &text(response).await);
    }
}

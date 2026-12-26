use std::sync::Arc;

use axum::http::StatusCode;
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use mydrawers::{
    auth::bearer,
    db::now,
    oauth::grants::{list_grants, revoke_grant},
    repo::users::{self, Role},
    secret::token_hash,
};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use crate::connection::{CALLBACK, Connection, VERIFIER, pair, parameter};

fn assert_refused((status, body): (StatusCode, Value), error: &str) {
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body, json!({ "error": error }));
}

#[tokio::test]
async fn second_use_of_a_code_revokes_the_grant() {
    let connection = Connection::new().await;
    let code = connection.code().await;
    let (_, tokens) = connection.redeem(&code, &[]).await;
    let (access, refresh) = pair(&tokens);
    assert!(connection.is_accepted(&access).await);

    assert_refused(connection.redeem(&code, &[]).await, "invalid_grant");
    assert_eq!(connection.grants().await, 0);
    assert!(!connection.is_accepted(&access).await);
    assert_refused(connection.refresh(&refresh).await, "invalid_grant");
}

#[tokio::test]
async fn code_works_for_a_minute() {
    let connection = Connection::new().await;
    let code = connection.code().await;
    let expiry = connection
        .app
        .number("SELECT expires_at FROM oauth_codes")
        .await;
    assert!((now() + 58..=now() + 60).contains(&expiry));
    connection
        .app
        .execute("UPDATE oauth_codes SET expires_at = unixepoch()")
        .await;
    assert_refused(connection.redeem(&code, &[]).await, "invalid_grant");
}

#[tokio::test]
async fn wrong_exchange_uses_up_the_code() {
    let connection = Connection::new().await;
    connection
        .app
        .execute(
            "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
             VALUES ('other', 'dcr', 'Other', '[]', unixepoch())",
        )
        .await;
    let other_verifier = VERIFIER.replace('d', "e");
    for change in [
        ("code_verifier", other_verifier.as_str()),
        ("client_id", "other"),
        ("redirect_uri", "https://app.example/callback"),
    ] {
        let code = connection.code().await;
        let refused = connection.redeem(&code, &[change]).await;
        assert_refused(refused, "invalid_grant");
        // Now even the right one is refused.
        assert_refused(connection.redeem(&code, &[]).await, "invalid_grant");
    }
    assert_eq!(
        connection
            .app
            .number("SELECT COUNT(*) FROM oauth_tokens")
            .await,
        0
    );
}

#[tokio::test]
async fn verifier_has_the_length_and_the_alphabet_of_the_standard() {
    let connection = Connection::new().await;
    let long = "a".repeat(127);
    for (verifier, valid) in [
        (long[..42].to_owned(), false),
        (long[..43].to_owned(), true),
        (format!("{long}~"), true),
        (format!("{long}aa"), false),
        (format!("{VERIFIER} "), false),
        (format!("{VERIFIER}+"), false),
        (format!("{VERIFIER}ș"), false),
    ] {
        // The right challenge, so only the form of the verifier can be the reason.
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(token_hash(&verifier));
        let path = connection.authorize(&[("code_challenge", &challenge)]);
        let approved = connection.decide(&path, &[("decision", "allow")]).await;
        let code = parameter(&approved, "code").unwrap();
        let answer = connection
            .redeem(&code, &[("code_verifier", &verifier)])
            .await;
        match valid {
            true => assert_eq!(answer.0, StatusCode::OK, "{verifier}"),
            false => assert_refused(answer, "invalid_grant"),
        }
    }
}

#[tokio::test]
async fn unreadable_exchange_leaves_the_code() {
    let connection = Connection::new().await;
    let code = connection.code().await;
    for (change, error) in [
        (("code_verifier", ""), "invalid_request"),
        (("code", ""), "invalid_request"),
        (("grant_type", ""), "invalid_request"),
        (
            ("grant_type", "client_credentials"),
            "unsupported_grant_type",
        ),
        (("grant_type", "refresh_token"), "invalid_request"),
        (("resource", "https://other.example/mcp"), "invalid_target"),
        (("client_id", "unknown"), "invalid_client"),
    ] {
        assert_refused(connection.redeem(&code, &[change]).await, error);
    }
    // What the client may leave out, and what it may add.
    let changes = [("client_id", ""), ("redirect_uri", ""), ("audience", "x")];
    assert_eq!(connection.redeem(&code, &changes).await.0, StatusCode::OK);
}

#[tokio::test]
async fn late_reuse_of_a_refresh_token_revokes_the_grant() {
    let connection = Connection::new().await;
    let (_, first) = connection.connect().await;
    let (_, tokens) = connection.refresh(&first).await;
    let (access, second) = pair(&tokens);

    connection
        .app
        .execute("UPDATE oauth_tokens SET rotated_at = rotated_at - 25")
        .await;
    let (status, _) = connection.refresh(&first).await;
    assert_eq!(status, StatusCode::OK);
    // The retry has not made the window longer.
    connection
        .app
        .execute("UPDATE oauth_tokens SET rotated_at = rotated_at - 6")
        .await;
    assert_refused(connection.refresh(&first).await, "invalid_grant");
    assert_eq!(connection.grants().await, 0);
    assert!(!connection.is_accepted(&access).await);
    assert_refused(connection.refresh(&second).await, "invalid_grant");
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_refreshes_all_succeed() {
    let connection = Arc::new(Connection::new().await);
    let (_, refresh) = connection.connect().await;
    let mut requests = JoinSet::new();
    for _ in 0..2 {
        let (connection, refresh) = (connection.clone(), refresh.clone());
        requests.spawn(async move { connection.refresh(&refresh).await });
    }
    for (status, tokens) in requests.join_all().await {
        assert_eq!(status, StatusCode::OK);
        let (access, refresh) = pair(&tokens);
        assert!(connection.is_accepted(&access).await);
        assert_eq!(connection.refresh(&refresh).await.0, StatusCode::OK);
    }
}

#[tokio::test]
async fn refresh_checks_the_client_and_the_resource() {
    let connection = Connection::new().await;
    connection
        .app
        .execute(
            "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
             VALUES ('other', 'dcr', 'Other', '[]', unixepoch())",
        )
        .await;
    let (_, refresh) = connection.connect().await;
    let send = async |name, value| {
        let fields = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            (name, value),
        ];
        connection.token(&fields).await
    };
    assert_refused(send("client_id", "other").await, "invalid_grant");
    assert_refused(send("client_id", "unknown").await, "invalid_client");
    let resource = "https://other.example/mcp";
    assert_refused(send("resource", resource).await, "invalid_target");
    let (status, _) = send("client_id", &connection.client_id).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn scope_only_narrows_the_access_token() {
    let connection = Connection::new().await;
    let (_, mut refresh) = connection.connect().await;
    let both = "notes:read notes:write";
    for (wanted, got) in [
        ("notes:read", "notes:read"),
        // The refresh token has kept its scopes.
        ("", both),
        ("notes:write notes:delete", both),
        ("offline_access", both),
    ] {
        let fields = [
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh),
            ("scope", wanted),
        ];
        let (_, tokens) = connection.token(&fields).await;
        assert_eq!(tokens["scope"], got, "{wanted}");
        let access;
        (access, refresh) = pair(&tokens);
        let identity = bearer::identify(&connection.app.state.db, &access).await;
        assert_eq!(identity.unwrap().unwrap().scopes.to_string(), got);
    }

    connection
        .app
        .execute("UPDATE oauth_grants SET scopes = 'notes:read'")
        .await;
    let fields = [
        ("grant_type", "refresh_token"),
        ("refresh_token", &refresh),
        ("scope", both),
    ];
    let (_, tokens) = connection.token(&fields).await;
    assert_eq!(tokens["scope"], "notes:read");
}

#[tokio::test]
async fn each_token_works_only_where_it_belongs() {
    let connection = Connection::new().await;
    let (access, refresh) = connection.connect().await;
    assert!(!connection.is_accepted(&refresh).await);
    assert_refused(connection.refresh(&access).await, "invalid_grant");

    let identity = bearer::identify(&connection.app.state.db, &access).await;
    assert_eq!(identity.unwrap().unwrap().label, "App");
    let stored = sqlx::query_scalar::<_, Vec<u8>>("SELECT token_hash FROM oauth_tokens");
    let stored = stored.fetch_all(&connection.app.state.db).await.unwrap();
    assert_eq!(stored.len(), 2);
    for token in [&access, &refresh] {
        assert!(stored.contains(&token_hash(token)));
    }
}

#[tokio::test]
async fn tokens_expire() {
    let connection = Connection::new().await;
    let (access, refresh) = connection.connect().await;
    let lifetimes = "SELECT expires_at - created_at FROM oauth_tokens ORDER BY kind";
    let lifetimes = sqlx::query_scalar::<_, i64>(lifetimes);
    let lifetimes = lifetimes.fetch_all(&connection.app.state.db).await.unwrap();
    assert_eq!(lifetimes, [3600, 90 * 24 * 3600]);

    let app = &connection.app;
    app.execute("UPDATE oauth_tokens SET expires_at = unixepoch()")
        .await;
    assert!(!connection.is_accepted(&access).await);
    assert_refused(connection.refresh(&refresh).await, "invalid_grant");
}

#[tokio::test]
async fn disabled_user_loses_everything() {
    let connection = Connection::new().await;
    let (access, refresh) = connection.connect().await;
    let code = connection.code().await;
    connection
        .app
        .execute("UPDATE users SET disabled_at = 1")
        .await;
    assert!(!connection.is_accepted(&access).await);
    assert_refused(connection.refresh(&refresh).await, "invalid_grant");
    assert_refused(connection.redeem(&code, &[]).await, "invalid_grant");
}

#[tokio::test]
async fn clients_can_revoke_only_their_own_tokens() {
    let connection = Connection::new().await;
    let (access, refresh) = connection.connect().await;
    connection.revoke(&access, "other").await;
    connection.revoke("mdf_unknown", "").await;
    assert!(connection.is_accepted(&access).await);
    // Any token of the grant is enough, and the client may leave out its id.
    connection.revoke(&access, "").await;
    assert_refused(connection.refresh(&refresh).await, "invalid_grant");
}

#[tokio::test]
async fn user_sees_and_disconnects_only_the_own_live_apps() {
    let connection = Connection::new().await;
    let app = &connection.app;
    let (db, user) = (&app.state.db, app.user_id.as_str());
    // Approved, but never finished by the client.
    connection.code().await;
    assert!(list_grants(db, user).await.unwrap().is_empty());

    let (access, _) = connection.connect().await;
    let grants = list_grants(db, user).await.unwrap();
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].client_name, "App");
    assert_eq!(grants[0].client_id, connection.client_id);
    assert_eq!(grants[0].scopes, "notes:read notes:write");

    let other = users::insert(
        db,
        "ion@example.com",
        "Ion",
        Role::Admin,
        Some("hash"),
        None,
    );
    let other = other.await.unwrap();
    assert!(list_grants(db, &other).await.unwrap().is_empty());
    assert!(!revoke_grant(db, &other, &grants[0].id).await.unwrap());
    assert!(connection.is_accepted(&access).await);
    assert!(revoke_grant(db, user, &grants[0].id).await.unwrap());
    assert!(!connection.is_accepted(&access).await);
    assert!(!revoke_grant(db, user, &grants[0].id).await.unwrap());
    assert!(list_grants(db, user).await.unwrap().is_empty());
}

#[tokio::test]
async fn dead_grants_are_cleaned_up_at_the_next_connection() {
    let connection = Connection::new().await;
    let app = &connection.app;
    connection.connect().await;
    app.execute("UPDATE oauth_tokens SET expires_at = unixepoch()")
        .await;
    app.execute("UPDATE oauth_codes SET expires_at = unixepoch()")
        .await;
    let (access, _) = connection.connect().await;
    assert!(connection.is_accepted(&access).await);
    for (count, expected) in [
        ("SELECT COUNT(*) FROM oauth_grants", 1),
        ("SELECT COUNT(*) FROM oauth_codes", 1),
        ("SELECT COUNT(*) FROM oauth_tokens", 2),
    ] {
        assert_eq!(app.number(count).await, expected, "{count}");
    }
    let grants = list_grants(&app.state.db, &app.user_id).await.unwrap();
    assert_eq!(grants.len(), 1);
}

#[tokio::test]
async fn revoked_grants_are_cleaned_up_with_their_codes_and_tokens() {
    let connection = Connection::new().await;
    let app = &connection.app;
    let (kept, _) = connection.connect().await;
    let (access, refresh) = connection.connect().await;
    connection.revoke(&access, "").await;
    let (_, tokens) = connection.redeem(&connection.code().await, &[]).await;
    for (count, expected) in [
        ("SELECT COUNT(*) FROM oauth_grants", 2),
        ("SELECT COUNT(*) FROM oauth_codes", 2),
        ("SELECT COUNT(*) FROM oauth_tokens", 4),
    ] {
        assert_eq!(app.number(count).await, expected, "{count}");
    }
    assert!(!connection.is_accepted(&access).await);
    assert_refused(connection.refresh(&refresh).await, "invalid_grant");
    assert!(connection.is_accepted(&kept).await);
    assert!(connection.is_accepted(&pair(&tokens).0).await);
}

#[tokio::test]
async fn last_use_is_written_at_most_once_an_hour() {
    let connection = Connection::new().await;
    let (access, _) = connection.connect().await;
    let last_used = "SELECT last_used_at FROM oauth_grants";
    assert!(connection.is_accepted(&access).await);
    assert!(connection.app.number(last_used).await >= now() - 60);
    for (age, change) in [
        (
            3000,
            "UPDATE oauth_grants SET last_used_at = unixepoch() - 3000",
        ),
        (
            0,
            "UPDATE oauth_grants SET last_used_at = unixepoch() - 3600",
        ),
    ] {
        connection.app.execute(change).await;
        assert!(connection.is_accepted(&access).await);
        let used = now() - connection.app.number(last_used).await;
        assert!((age..age + 60).contains(&used), "{used}");
    }
}

#[tokio::test]
async fn code_is_bound_to_the_exact_redirect_uri() {
    let connection = Connection::new().await;
    let code = connection.code().await;
    let uri = format!("{CALLBACK}&more=1");
    let refused = connection.redeem(&code, &[("redirect_uri", &uri)]).await;
    assert_refused(refused, "invalid_grant");
}

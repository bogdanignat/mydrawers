//! Returns from Google that must not be trusted.

use axum::{http::StatusCode, response::Response};
use mydrawers::db::now;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{
    common::{location, text},
    provider::{Google, sign},
};

/// With a user whom the usual ID token signs in, so only the tested check can refuse it.
async fn google_with_linked_user() -> Google {
    let google = Google::new().await;
    let link = "UPDATE users SET google_sub = 'google-ion'";
    google.app.execute(link).await;
    google
}

async fn assert_refused(response: Response, message: &str) {
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(!response.headers().contains_key("set-cookie"));
    assert!(text(response).await.contains(message));
}

#[tokio::test]
async fn state_works_once_in_its_own_browser() {
    const EXPIRED: &str = "This sign-in has expired.";
    let google = google_with_linked_user().await;
    let started = google.start("/auth/google", "").await;
    let code = google.approve(&started, |_| {});
    let accepted = google.callback(&started, &code, &started.browser).await;
    assert_eq!(location(&accepted), "/");
    let reused = google.callback(&started, &code, &started.browser).await;
    assert_refused(reused, EXPIRED).await;

    let other = google.start("/auth/google", "").await;
    for wrong in ["", &other.browser] {
        let started = google.start("/auth/google", "").await;
        let code = google.approve(&started, |_| {});
        // The attempt from the wrong browser uses up the state for the right one.
        for browser in [wrong, &started.browser] {
            assert_refused(google.callback(&started, &code, browser).await, EXPIRED).await;
        }
    }

    let started = google.start("/auth/google", "").await;
    let expire = "UPDATE oauth_states SET expires_at = unixepoch()";
    google.app.execute(expire).await;
    let code = google.approve(&started, |_| {});
    let expired = google.callback(&started, &code, &started.browser).await;
    assert_refused(expired, EXPIRED).await;

    let stateless = google.app.get("/auth/google/callback?code=a", "").await;
    assert_eq!(stateless.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn database_has_only_hashes_of_the_tokens() {
    let google = Google::new().await;
    let invite = google.app.invite("ion@example.com").await;
    let started = google
        .start(&format!("/auth/google?invite={invite}"), "")
        .await;
    let (_, browser) = started.browser.split_once('=').unwrap();
    let stored = sqlx::query_as::<_, (Vec<u8>, Vec<u8>, Vec<u8>)>(
        "SELECT state_hash, browser_hash, token_hash
         FROM oauth_states JOIN invites ON invites.id = oauth_states.invite_id",
    );
    let stored = stored.fetch_one(&google.app.state.db).await.unwrap();
    let hash = |secret: &str| Sha256::digest(secret).to_vec();
    let state = started.parameter("state");
    assert_eq!(stored, (hash(&state), hash(browser), hash(&invite)));
}

#[tokio::test]
async fn id_token_must_be_valid_for_this_sign_in() {
    const FAILED: &str = "Google sign-in failed.";
    let google = google_with_linked_user().await;
    let changes: [fn(&mut Value); 9] = [
        |claims| claims["nonce"] = "another".into(),
        |claims| claims["nonce"] = Value::Null,
        |claims| claims["aud"] = "another-client".into(),
        |claims| claims["aud"] = vec!["client-id", "another-client"].into(),
        |claims| claims["iss"] = "https://accounts.google.com".into(),
        |claims| claims["exp"] = (now() - 1).into(),
        |claims| claims["email_verified"] = false.into(),
        |claims| claims["email_verified"] = Value::Null,
        |claims| claims["email"] = Value::Null,
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let response = google.sign_in("/auth/google", "", change).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "change {index}");
        assert_refused(response, FAILED).await;
    }

    // Signed for other claims.
    let started = google.start("/auth/google", "").await;
    let claims = |sub: &str| {
        let nonce = started.parameter("nonce");
        let issuer = started.url.origin().ascii_serialization();
        serde_json::json!({
            "iss": issuer, "aud": "client-id", "sub": sub, "nonce": nonce, "iat": now(),
            "exp": now() + 60, "email": "ion@example.com", "email_verified": true,
        })
    };
    let (wanted, signed) = (sign(&claims("google-ion")), sign(&claims("another")));
    let (message, _) = wanted.rsplit_once('.').unwrap();
    let (_, signature) = signed.rsplit_once('.').unwrap();
    let code = google.issue(&started, format!("{message}.{signature}"));
    let forged = google.callback(&started, &code, &started.browser).await;
    assert_refused(forged, FAILED).await;

    // The code is bound to the verifier of the sign-in that it was issued for.
    let (first, second) = (
        google.start("/auth/google", "").await,
        google.start("/auth/google", "").await,
    );
    let code = google.approve(&first, |claims| {
        claims["nonce"] = second.parameter("nonce").into();
    });
    let stolen = google.callback(&second, &code, &second.browser).await;
    assert_refused(stolen, FAILED).await;

    assert_eq!(google.app.number("SELECT COUNT(*) FROM sessions").await, 0);
    let accepted = google.sign_in("/auth/google", "", |_| {}).await;
    assert_eq!(location(&accepted), "/");
}

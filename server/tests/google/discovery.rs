//! The provider's metadata: how it is served and how the app keeps it.

use std::{
    future::ready,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use axum::{
    Json,
    http::StatusCode,
    routing::{MethodRouter, get},
};
use serde_json::{Value, json};
use tokio::time::{advance, pause, resume};

use crate::{
    common::location,
    provider::{Google, Grants},
};

#[derive(Clone, Default)]
pub struct Discovery {
    reads: Arc<AtomicUsize>,
    broken: Arc<AtomicBool>,
}

impl Discovery {
    pub fn route(&self, issuer: &str) -> MethodRouter<Grants> {
        let discovery = self.clone();
        let metadata = metadata(issuer);
        get(move || {
            discovery.reads.fetch_add(1, SeqCst);
            ready(match discovery.broken.load(SeqCst) {
                true => Err(StatusCode::SERVICE_UNAVAILABLE),
                false => Ok(metadata),
            })
        })
    }
}

fn metadata(issuer: &str) -> Json<Value> {
    Json(json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/authorize"),
        "token_endpoint": format!("{issuer}/token"),
        "jwks_uri": format!("{issuer}/jwks"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["RS256"],
    }))
}

async fn sign_in(google: &Google) {
    let response = google.sign_in("/auth/google", "", |_| {}).await;
    assert_eq!(location(&response), "/");
}

#[tokio::test]
async fn metadata_is_kept_and_outlives_an_outage() {
    let link = "UPDATE users SET google_sub = 'google-ion'";
    let google = Google::new().await;
    google.app.execute(link).await;
    sign_in(&google).await;
    sign_in(&google).await;
    assert_eq!(google.discovery.reads.load(SeqCst), 1);

    let mut google = Google::new().await;
    google.app.execute(link).await;
    let config = Arc::get_mut(&mut google.app.state.config).unwrap();
    // Expired as soon as it is read.
    config.google.as_mut().unwrap().metadata_lifetime = Duration::ZERO;
    sign_in(&google).await;
    assert_eq!(google.discovery.reads.load(SeqCst), 2);
    google.discovery.broken.store(true, SeqCst);
    sign_in(&google).await;
    // It was asked again only at the start; the return used the old one immediately.
    assert_eq!(google.discovery.reads.load(SeqCst), 3);
}

async fn pass(time: Duration) {
    pause();
    advance(time).await;
    resume();
}

#[tokio::test]
async fn during_an_outage_metadata_is_asked_for_every_minute_and_used_for_a_day() {
    const MINUTE: Duration = Duration::from_secs(60);
    let google = Google::new().await;
    let link = "UPDATE users SET google_sub = 'google-ion'";
    google.app.execute(link).await;
    let reads = || google.discovery.reads.load(SeqCst);
    sign_in(&google).await;
    google.discovery.broken.store(true, SeqCst);

    pass(60 * MINUTE).await;
    sign_in(&google).await;
    sign_in(&google).await;
    assert_eq!(reads(), 2);
    pass(MINUTE).await;
    sign_in(&google).await;
    assert_eq!(reads(), 3);

    pass(23 * 60 * MINUTE).await;
    for _ in 0..2 {
        let refused = google.app.get("/auth/google", "").await;
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(reads(), 4);
    }
    google.discovery.broken.store(false, SeqCst);
    pass(MINUTE).await;
    sign_in(&google).await;
    assert_eq!(reads(), 5);
}

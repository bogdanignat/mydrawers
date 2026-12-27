//! Asks an address whether it wants the messages, so that nobody can subscribe someone else's.

use serde::Deserialize;
use serde_json::json;
use subtle::ConstantTimeEq;
use uuid::Uuid;

use super::{
    Error, Result,
    message::{Recipient, problem},
};
use crate::{outbound::webhook::Post, secret::Secret};

#[derive(Deserialize)]
struct Echo {
    challenge: String,
}

pub async fn verify(post: &Post, recipient: Recipient, now: i64) -> Result<()> {
    // Lives only as long as this request.
    let challenge = Secret::random("").map_err(anyhow::Error::from)?;
    let id = format!("msg_verification_{}", Uuid::now_v7());
    let host = recipient.url.host_str().unwrap_or_default().to_owned();
    let body = json!({ "type": "verification", "challenge": challenge.expose() });
    let mut message = recipient.message(&id, &body, now);
    message.read_answer = true;

    let posted = post(message).await;
    let echoed = posted.as_ref().is_ok_and(|a| echoes(&a.body, &challenge));
    let reason = match problem(&posted) {
        None if echoed => return Ok(()),
        None => "challenge_failed",
        Some(reason) => reason,
    };
    tracing::warn!(host, reason, "the address of a webhook was not verified");
    // For the app, a redirect is only a wrong answer.
    Err(Error::Callback(match reason {
        "http_3xx" => "challenge_failed",
        other => other,
    }))
}

fn echoes(body: &[u8], challenge: &Secret) -> bool {
    let echo = serde_json::from_slice::<Echo>(body);
    let expected = challenge.expose().as_bytes();
    echo.is_ok_and(|echo| echo.challenge.as_bytes().ct_eq(expected).into())
}

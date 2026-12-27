//! Standard Webhooks: HMAC-SHA256 over the id, the moment and the exact bytes of a message.

use base64::{Engine, prelude::BASE64_STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

/// The secret that a receiver has chosen.
pub struct SigningKey(Vec<u8>);

impl SigningKey {
    /// `whsec_` and 24 to 64 bytes as strict base64.
    pub fn parse(secret: &str) -> Option<Self> {
        let key = BASE64_STANDARD
            .decode(secret.strip_prefix("whsec_")?)
            .ok()?;
        (24..=64).contains(&key.len()).then_some(Self(key))
    }

    pub fn sign(&self, id: &str, now: i64, body: &[u8]) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.0).expect("any length is valid");
        mac.update(format!("{id}.{now}.").as_bytes());
        mac.update(body);
        let signature = BASE64_STANDARD.encode(mac.finalize().into_bytes());
        format!("v1,{signature}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The public example in the tests of the Standard Webhooks libraries.
    #[test]
    fn signs_like_the_specification() {
        let key = SigningKey::parse("whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw").unwrap();
        let id = "msg_p5jXN8AQM9LWM0D4loKWxJek";
        let signature = key.sign(id, 1614265330, br#"{"test": 2432232314}"#);
        assert_eq!(signature, "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=");
    }

    #[test]
    fn only_strict_secrets_of_the_right_length_are_accepted() {
        let secret = |length| format!("whsec_{}", BASE64_STANDARD.encode(vec![7; length]));
        for length in [24, 25, 64] {
            assert!(SigningKey::parse(&secret(length)).is_some(), "{length}");
        }
        let unpadded = secret(25).trim_end_matches('=').to_owned();
        for invalid in [
            "",
            "whsec_",
            &secret(23),
            &secret(65),
            &secret(24)["whsec_".len()..],
            &unpadded,
            &format!("{} ", secret(24)),
            &secret(24).replacen("Bw", "-_", 1),
        ] {
            assert!(SigningKey::parse(invalid).is_none(), "{invalid}");
        }
    }
}

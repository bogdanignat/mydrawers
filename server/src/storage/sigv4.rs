//! AWS Signature Version 4 for S3: in headers, over the whole payload, without a query.

use chrono::DateTime;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use crate::config::S3Config;

pub struct Request<'a> {
    pub method: &'a str,
    /// Only with characters that need no percent-encoding.
    pub path: &'a str,
    /// Those that are signed, in lower case and in the order of their names.
    pub headers: &'a [(&'a str, &'a str)],
    pub payload_hash: &'a str,
}

/// The value of the `Authorization` header. `date` is the one from `amz_date`.
pub fn authorization(config: &S3Config, date: &str, request: &Request) -> String {
    let names: Vec<_> = request.headers.iter().map(|(name, _)| *name).collect();
    let names = names.join(";");
    let headers = request.headers.iter();
    let headers: String = headers
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect();
    let canonical = format!(
        "{}\n{}\n\n{headers}\n{names}\n{}",
        request.method, request.path, request.payload_hash
    );

    let (day, _) = date.split_once('T').unwrap_or((date, ""));
    let scope = format!("{day}/{}/s3/aws4_request", config.region);
    let hash = sha256_hex(canonical.as_bytes());
    let to_sign = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{hash}");

    let mut key = format!("AWS4{}", config.secret_access_key.expose()).into_bytes();
    for part in scope.split('/') {
        key = hmac(&key, part);
    }
    let signature = hex(&hmac(&key, &to_sign));
    let id = &config.access_key_id;
    format!("AWS4-HMAC-SHA256 Credential={id}/{scope},SignedHeaders={names},Signature={signature}")
}

/// The value of the `x-amz-date` header.
pub fn amz_date(unix_seconds: i64) -> String {
    let time = DateTime::from_timestamp_secs(unix_seconds).unwrap_or_default();
    time.format("%Y%m%dT%H%M%SZ").to_string()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hmac(key: &[u8], message: &str) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any length is valid");
    mac.update(message.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::Secret;

    /// "GET Object" from "Signature Calculations for the Authorization Header" in the AWS docs of S3.
    #[test]
    fn signs_like_the_example_of_aws() {
        let config = S3Config {
            endpoint: "https://examplebucket.s3.amazonaws.com".parse().unwrap(),
            bucket: "examplebucket".to_owned(),
            region: "us-east-1".to_owned(),
            access_key_id: "AKIAIOSFODNN7EXAMPLE".to_owned(),
            secret_access_key: Secret::new("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_owned()),
        };
        let date = amz_date(1_369_353_600);
        assert_eq!(date, "20130524T000000Z");
        let payload_hash = sha256_hex(b"");
        let request = Request {
            method: "GET",
            path: "/test.txt",
            headers: &[
                ("host", "examplebucket.s3.amazonaws.com"),
                ("range", "bytes=0-9"),
                ("x-amz-content-sha256", &payload_hash),
                ("x-amz-date", &date),
            ],
            payload_hash: &payload_hash,
        };
        assert_eq!(
            authorization(&config, &date, &request),
            "AWS4-HMAC-SHA256 \
             Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,\
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date,\
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }
}

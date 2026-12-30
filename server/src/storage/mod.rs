//! Where the content of files is kept, outside the database.

mod client;
mod sigv4;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use axum::http::StatusCode;
use openidconnect::reqwest;

use crate::config::StorageConfig;
use client::S3Client;

type Files = HashMap<String, Vec<u8>>;

#[derive(Clone)]
pub struct Storage {
    pub content: Content,
    /// How large the files in all drawers of a user can be together.
    pub quota_gb: i64,
}

#[derive(Clone)]
pub enum Content {
    S3(Arc<S3Client>),
    /// For tests, which need no server then.
    Memory(Arc<Mutex<Files>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not a valid key for a stored file")]
    InvalidKey,
    #[error("the stored file is larger than allowed")]
    TooLarge,
    /// Also if it takes too long.
    #[error("cannot reach the file storage")]
    Unreachable,
    #[error("the file storage answered with status {0}")]
    Refused(StatusCode),
}

impl Storage {
    pub fn s3(config: StorageConfig) -> Result<Self, reqwest::Error> {
        Ok(Self {
            content: Content::S3(Arc::new(S3Client::new(config.s3)?)),
            quota_gb: config.quota_gb,
        })
    }

    pub fn in_memory() -> Self {
        Self {
            content: Content::Memory(Arc::default()),
            quota_gb: 2,
        }
    }

    /// Replaces the file if there is one.
    pub async fn put(&self, key: &str, bytes: Vec<u8>) -> Result<(), Error> {
        check(key)?;
        match &self.content {
            Content::S3(client) => client.put(key, bytes).await,
            Content::Memory(files) => {
                lock(files).insert(key.to_owned(), bytes);
                Ok(())
            }
        }
    }

    /// `None` if there is no such file.
    pub async fn get(&self, key: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, Error> {
        check(key)?;
        match &self.content {
            Content::S3(client) => client.get(key, max_bytes).await,
            Content::Memory(files) => match lock(files).get(key) {
                Some(bytes) if bytes.len() > max_bytes => Err(Error::TooLarge),
                found => Ok(found.cloned()),
            },
        }
    }

    /// Safe to repeat: a file that is not there counts as deleted.
    pub async fn delete(&self, key: &str) -> Result<(), Error> {
        check(key)?;
        match &self.content {
            Content::S3(client) => client.delete(key).await,
            Content::Memory(files) => {
                lock(files).remove(key);
                Ok(())
            }
        }
    }
}

fn lock(files: &Mutex<Files>) -> MutexGuard<'_, Files> {
    files.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Without dots, empty parts or anything to encode, a key cannot lead to another path.
fn check(key: &str) -> Result<(), Error> {
    let allowed = |byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-');
    let valid = key
        .split('/')
        .all(|part| !part.is_empty() && part.bytes().all(allowed));
    valid.then_some(()).ok_or(Error::InvalidKey)
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;
    use crate::config::Config;

    const KEY: &str = "files/0198c5a0-7d1e-7b3a-9f00-3c2b1a000001";

    async fn keeps_files(storage: &Storage) {
        let bytes: Vec<u8> = (0..=255).cycle().take(100_000).collect();
        storage.put(KEY, bytes.clone()).await.unwrap();
        let read = storage.get(KEY, bytes.len()).await.unwrap();
        assert!(read.unwrap() == bytes);
        let too_large = storage.get(KEY, bytes.len() - 1).await;
        assert_eq!(too_large, Err(Error::TooLarge));

        storage.put(KEY, Vec::new()).await.unwrap();
        assert_eq!(storage.get(KEY, 0).await, Ok(Some(Vec::new())));

        storage.delete(KEY).await.unwrap();
        assert_eq!(storage.get(KEY, bytes.len()).await, Ok(None));
        storage.delete(KEY).await.unwrap();
    }

    #[tokio::test]
    async fn memory_keeps_files() {
        keeps_files(&Storage::in_memory()).await;
    }

    #[tokio::test]
    #[ignore = "needs an S3 server: scripts/test-storage.sh"]
    async fn s3_server_keeps_files() {
        let config = Config::from_env(env::var).unwrap();
        keeps_files(&Storage::s3(config.s3.unwrap()).unwrap()).await;
    }

    #[tokio::test]
    async fn keys_that_could_lead_elsewhere_are_refused() {
        let storage = Storage::in_memory();
        for key in [
            "",
            "/files/a",
            "files/",
            "files//a",
            "files/../a",
            "..",
            "files/a.txt",
            "files/A",
            "files/%2e%2e",
            "files/a?acl",
            "files/a#b",
            "files\\a",
            "files/a b",
            "files/ă",
        ] {
            let refused = Err(Error::InvalidKey);
            assert_eq!(storage.put(key, vec![1]).await, refused, "{key}");
            assert_eq!(storage.get(key, 1).await, Err(Error::InvalidKey), "{key}");
            assert_eq!(storage.delete(key).await, refused, "{key}");
        }
    }
}

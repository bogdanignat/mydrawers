use argon2::{
    Algorithm, Argon2, Params, PasswordHash, PasswordHasher, PasswordVerifier, Version,
    password_hash::Error::PasswordInvalid,
};
use tokio::{sync::Semaphore, task::spawn_blocking};

/// Each hash takes 19 MiB and a CPU core, so a burst of logins has to queue.
static SLOTS: Semaphore = Semaphore::const_new(2);

pub async fn hash(password: &str) -> anyhow::Result<String> {
    let password = password.to_owned();
    in_slot(move || Ok(argon2()?.hash_password(password.as_bytes())?.to_string())).await
}

/// Without a stored hash it does the same work and fails, so the time does not reveal the account.
pub async fn verify(password: &str, stored_hash: Option<&str>) -> anyhow::Result<bool> {
    let Some(stored_hash) = stored_hash else {
        hash(password).await?;
        return Ok(false);
    };
    let (password, stored_hash) = (password.to_owned(), stored_hash.to_owned());
    in_slot(move || {
        let stored_hash = PasswordHash::new(&stored_hash)?;
        match argon2()?.verify_password(password.as_bytes(), &stored_hash) {
            Ok(()) => Ok(true),
            Err(PasswordInvalid) => Ok(false),
            Err(error) => Err(error.into()),
        }
    })
    .await
}

fn argon2() -> argon2::Result<Argon2<'static>> {
    let params = Params::new(19_456, 2, 1, None)?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

async fn in_slot<T: Send + 'static>(
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    let slot = SLOTS.acquire().await?;
    spawn_blocking(move || {
        // Held by the work itself: it goes on even if the client disconnects.
        let _slot = slot;
        work()
    })
    .await?
}

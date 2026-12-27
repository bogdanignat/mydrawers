//! Copies of the whole database, made while it is in use. They have everything in them: the private
//! notes of all users, email addresses, hashes of passwords and tokens.

use std::{
    fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::Context;
use chrono::{DateTime, NaiveDateTime};
use sqlx::SqlitePool;
use tokio::task::spawn_blocking;

use crate::db;

const KEPT: usize = 10;
const FILE_NAME: &str = "mydrawers-%Y%m%dT%H%M%SZ.db";
const NOT_PREPARED: &str = "cannot prepare the directory of the copies";

pub struct Backup {
    pub file_name: String,
    pub size_bytes: u64,
    /// The copy has everything that was saved before this moment.
    pub created_at: i64,
}

/// Saves a copy in `backups`, next to the database, and deletes the oldest ones made here.
/// Returns `None` if another copy is being made.
pub async fn create(db: &SqlitePool) -> anyhow::Result<Option<Backup>> {
    let db = db.clone();
    // SQLite goes on with the copy even if the request is dropped, so the slot has to stay taken.
    tokio::spawn(async move { save(&db).await }).await?
}

async fn save(db: &SqlitePool) -> anyhow::Result<Option<Backup>> {
    let directory = directory(db.connect_options().get_filename())?;
    let slot = spawn_blocking(move || Slot::try_take(directory)).await?;
    let Some(slot) = slot.context(NOT_PREPARED)? else {
        return Ok(None);
    };
    copy(db, &slot.partial.0).await?;
    let saved = spawn_blocking(move || slot.publish()).await?;
    saved
        .context("cannot save the copy of the database")
        .map(Some)
}

/// Writes a copy to `output`, and nothing else. Waits if another copy is being made.
pub async fn write(db: &SqlitePool, output: &mut impl Write) -> anyhow::Result<()> {
    let directory = directory(db.connect_options().get_filename())?;
    let slot = spawn_blocking(move || Slot::wait(directory)).await?;
    let slot = slot.context(NOT_PREPARED)?;
    copy(db, &slot.partial.0).await?;
    let mut content = File::open(&slot.partial.0)?;
    // Its content can still be read, but nothing stays behind if the process is killed from here on.
    drop(slot);
    io::copy(&mut content, output).context("cannot write the copy")?;
    output.flush().context("cannot write the copy")?;
    Ok(())
}

/// Reads a single moment of the database while others write to it. It never runs a checkpoint, which
/// only Litestream may do. `path` has to be an empty file, so that its mode is already set.
async fn copy(db: &SqlitePool, path: &Path) -> anyhow::Result<()> {
    let path = path.to_str().context("the path is not valid UTF-8")?;
    let copied = sqlx::query("VACUUM INTO ?").bind(path).execute(db).await;
    copied.context("cannot copy the database")?;
    Ok(())
}

fn directory(database: &Path) -> anyhow::Result<PathBuf> {
    let parent = database.parent();
    let parent = parent.filter(|parent| !parent.as_os_str().is_empty());
    let parent = parent.context("the path of the database has no directory")?;
    Ok(parent.join("backups"))
}

/// Deleted when it goes out of scope, unless it was renamed.
struct PrivateFile(PathBuf);

impl PrivateFile {
    fn create(path: PathBuf) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        options.open(&path)?;
        Ok(Self(path))
    }
}

impl Drop for PrivateFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The right to add a copy to the directory. Only one exists at a time, also between processes.
struct Slot {
    directory: PathBuf,
    created_at: i64,
    // Above the lock, so it is deleted first: the next slot has a file with the same name.
    partial: PrivateFile,
    /// The directory itself.
    lock: File,
}

impl Slot {
    /// Returns `None` if a copy is in progress.
    fn try_take(directory: PathBuf) -> io::Result<Option<Self>> {
        let lock = open(&directory)?;
        match lock.try_lock() {
            Ok(()) => Self::new(directory, lock).map(Some),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Waits for the copy in progress.
    fn wait(directory: PathBuf) -> io::Result<Self> {
        let lock = open(&directory)?;
        lock.lock()?;
        Self::new(directory, lock)
    }

    /// Waits for a second that has no copy yet. `lock` is already taken.
    fn new(directory: PathBuf, lock: File) -> io::Result<Self> {
        let created_at = loop {
            let now = db::now();
            if !directory.join(file_name(now)).try_exists()? {
                break now;
            }
            thread::sleep(Duration::from_millis(50));
        };
        let partial = directory.join("partial.tmp");
        // Left by a process that was killed.
        let _ = fs::remove_file(&partial);
        Ok(Self {
            partial: PrivateFile::create(partial)?,
            directory,
            created_at,
            lock,
        })
    }

    fn publish(self) -> io::Result<Backup> {
        let content = File::open(&self.partial.0)?;
        content.sync_all()?;
        let file_name = file_name(self.created_at);
        fs::rename(&self.partial.0, self.directory.join(&file_name))?;
        // The new name has to survive a power cut before an older copy is deleted.
        self.lock.sync_all()?;
        if let Err(error) = delete_old(&self.directory, &file_name) {
            tracing::warn!(%error, "cannot delete the old copies of the database");
        }
        Ok(Backup {
            file_name,
            size_bytes: content.metadata()?.len(),
            created_at: self.created_at,
        })
    }
}

/// Creates the directory if needed, for its owner only.
fn open(directory: &Path) -> io::Result<File> {
    let mut builder = DirBuilder::new();
    builder.recursive(true).mode(0o700).create(directory)?;
    // It may have been there before, with another mode.
    fs::set_permissions(directory, Permissions::from_mode(0o700))?;
    File::open(directory)
}

fn file_name(unix_seconds: i64) -> String {
    let time = DateTime::from_timestamp_secs(unix_seconds).unwrap_or_default();
    time.format(FILE_NAME).to_string()
}

fn is_file_name(name: &str) -> bool {
    let time = NaiveDateTime::parse_from_str(name, FILE_NAME);
    // Parsing alone also accepts other forms, such as spaces before a number.
    time.is_ok_and(|time| time.format(FILE_NAME).to_string() == name)
}

/// `newest` always stays, even if the clock was set back and its name is not the last one.
fn delete_old(directory: &Path, newest: &str) -> io::Result<()> {
    let mut others = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if let Ok(name) = entry.file_name().into_string()
            && name != newest
            && is_file_name(&name)
            && entry.file_type()?.is_file()
        {
            others.push(name);
        }
    }
    // The names have the order of time.
    others.sort_unstable();
    let extra = (others.len() + 1).saturating_sub(KEPT);
    for name in &others[..extra] {
        fs::remove_file(directory.join(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use tokio::time::{sleep, timeout};

    use super::*;

    const LIMIT: Duration = Duration::from_secs(30);

    #[test]
    fn database_without_a_directory_is_refused() {
        for path in [":memory:", "file:sqlx-in-memory-0", "test.db", "/", ""] {
            assert!(directory(Path::new(path)).is_err(), "{path}");
        }
        let backups = directory(Path::new("/data/mydrawers.db")).unwrap();
        assert_eq!(backups, Path::new("/data/backups"));
    }

    #[tokio::test]
    async fn failed_copy_leaves_nothing_behind() {
        let directory = tempfile::tempdir().unwrap();
        let db = db::open(&directory.path().join("test.db")).await.unwrap();
        db.close().await;
        assert!(create(&db).await.is_err());
        let left = fs::read_dir(directory.path().join("backups")).unwrap();
        assert_eq!(left.count(), 0);
    }

    #[tokio::test]
    async fn abandoned_copy_keeps_its_slot_until_it_ends() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("test.db");
        db::open(&path).await.unwrap().close().await;
        let pool = SqlitePoolOptions::new().max_connections(1);
        let options = SqliteConnectOptions::new().filename(&path);
        let db = pool.connect_with(options).await.unwrap();
        // The copy cannot end while the only connection is in use.
        let connection = db.acquire().await.unwrap();
        let backups = directory.path().join("backups");
        let abandoned = tokio::spawn({
            let db = db.clone();
            async move { create(&db).await }
        });
        let started = async {
            while !backups.join("partial.tmp").exists() {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(LIMIT, started).await.expect("no copy was started");
        abandoned.abort();
        assert!(abandoned.await.is_err_and(|error| error.is_cancelled()));
        assert!(create(&db).await.unwrap().is_none());

        drop(connection);
        let saved = async {
            loop {
                if let Some(saved) = create(&db).await.unwrap() {
                    break saved;
                }
                sleep(Duration::from_millis(5)).await;
            }
        };
        let saved = timeout(LIMIT, saved).await.expect("the slot stays taken");
        let left = fs::read_dir(&backups).unwrap();
        let left = left.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let left: Vec<_> = left.collect();
        // The abandoned one was also saved.
        assert!(left.len() == 2 && left.iter().all(|name| is_file_name(name)));
        let copy = SqliteConnectOptions::new().filename(backups.join(saved.file_name));
        let copy = SqlitePool::connect_with(copy.read_only(true))
            .await
            .unwrap();
        let check = sqlx::query_scalar::<_, String>("PRAGMA integrity_check");
        assert_eq!(check.fetch_all(&copy).await.unwrap(), ["ok"]);
    }
}

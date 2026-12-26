//! What a test logs, without what the tests next to it log.

use std::{
    fs::{self, File},
    sync::{Mutex, Once},
};

use tempfile::NamedTempFile;
use tracing::subscriber::{DefaultGuard, set_default, set_global_default};

/// `tracing` remembers for the whole process whether anyone wants an event. A thread without a
/// subscriber could answer for all of them that nobody does, so every thread gets one that wants
/// everything and writes nothing.
pub fn want_everything() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| set_global_default(tracing_subscriber::registry()).unwrap());
}

/// Records this thread until it goes out of scope.
pub struct Log {
    file: NamedTempFile,
    _guard: DefaultGuard,
}

impl Log {
    pub fn start() -> Self {
        want_everything();
        let file = NamedTempFile::new().unwrap();
        let writer = File::options().append(true).open(file.path()).unwrap();
        let subscriber = tracing_subscriber::fmt().with_writer(Mutex::new(writer));
        Self {
            file,
            _guard: set_default(subscriber.finish()),
        }
    }

    pub fn text(&self) -> String {
        fs::read_to_string(self.file.path()).unwrap()
    }

    pub fn clear(&self) {
        fs::write(self.file.path(), "").unwrap();
    }
}

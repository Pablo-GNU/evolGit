//! The Recent list in the app data directory: one small JSON file written by
//! Rust, never inside a repository and never in `.git` (`D6`). It holds names,
//! environments, paths and when they were last opened, and nothing sensitive.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, PoisonError,
    },
    time::{SystemTime, UNIX_EPOCH},
};

use evolgit_wire::recent::{RecentRepositoryDto, MAX_RECENT_REPOSITORIES};

/// The file inside the app data directory.
const FILE_NAME: &str = "recent-repositories.json";

/// Held while one write reads, changes and replaces the file.
static WRITING: Mutex<()> = Mutex::new(());

/// Where the Recent list lives.
#[derive(Debug, Default)]
pub struct RecentStore {
    file: Option<PathBuf>,
}

impl RecentStore {
    /// `directory` is the app data directory; it is created when the list is written.
    pub fn in_directory(directory: impl AsRef<Path>) -> Self {
        Self {
            file: Some(directory.as_ref().join(FILE_NAME)),
        }
    }

    /// The file this store reads and writes; none when it has no directory.
    pub fn path(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// The list, most recent first. A missing, unreadable or corrupt file is an
    /// empty list: the Recent list never fails the app.
    pub fn list(&self) -> Vec<RecentRepositoryDto> {
        let Some(file) = self.file.as_deref() else {
            return Vec::new();
        };
        fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<RecentRepositoryDto>>(&text).ok())
            .map(|entries| entries.into_iter().take(MAX_RECENT_REPOSITORIES).collect())
            .unwrap_or_default()
    }

    /// Puts `entry` first, replacing an older entry for the same environment and
    /// path, and keeps at most ten. The file is replaced atomically: a temporary
    /// file in the same directory, then a rename. `Err` leaves the file as it was.
    /// Reading, changing and writing the list is one step across the process: the
    /// app is the only writer, and two Opens at once must not drop one entry
    /// (`D6`, `D13`).
    pub fn record(&self, entry: RecentRepositoryDto) -> io::Result<()> {
        let Some(file) = self.file.as_deref() else {
            return Ok(());
        };
        // Poisoning cannot leave the list half-written: the file is replaced as a whole.
        let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.list();
        entries.retain(|existing| !existing.same_repository(&entry));
        entries.insert(0, entry);
        entries.truncate(MAX_RECENT_REPOSITORIES);
        let text = serde_json::to_string_pretty(&entries)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        replace_atomically(file, text.as_bytes())
    }
}

/// Writes `bytes` to `file` through a temporary file of the same directory and a
/// rename, so that a reader sees the old list or the new one, never half of one.
/// A failed write leaves neither a partial file nor a temporary one behind.
fn replace_atomically(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let missing = |what: &str| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("The Recent list has no {what}"),
        )
    };
    let directory = file.parent().ok_or_else(|| missing("directory"))?;
    let name = file.file_name().ok_or_else(|| missing("file name"))?;
    fs::create_dir_all(directory)?;
    let mut temporary = std::ffi::OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}.{}.tmp", std::process::id(), next_temporary()));
    let temporary = directory.join(temporary);
    if let Err(error) = fs::write(&temporary, bytes) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temporary, file) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

/// Makes the temporary name of one write distinct from another's, so that two
/// opens at once never write the same temporary file.
fn next_temporary() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Milliseconds since the Unix epoch; zero for a clock set before it.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| u64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;

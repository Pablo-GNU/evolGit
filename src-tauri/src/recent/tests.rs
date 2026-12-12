#![allow(clippy::unwrap_used)]

//! The store is tested through what it writes and reads, never through its
//! internals: the file in the app data directory is the whole contract.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    time::{SystemTime, UNIX_EPOCH},
};

use evolgit_wire::{
    base64,
    dto::PathDto,
    environments::EnvironmentDto,
    recent::{RecentRepositoryDto, MAX_RECENT_REPOSITORIES},
};

use super::{now_ms, RecentStore};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "evolgit-recent-{}-{nonce}-{sequence}",
            process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// The entries of the directory, sorted by name: what a write left behind.
    fn entries(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A test may have made the directory read-only.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
        if let Err(error) = fs::remove_dir_all(&self.0) {
            assert!(
                std::thread::panicking(),
                "temporary directory cleanup: {error}"
            );
        }
    }
}

fn path(display: &str) -> PathDto {
    PathDto {
        display: display.into(),
        raw: base64::encode(display.as_bytes()),
    }
}

fn entry(display: &str, last_opened_at: u64) -> RecentRepositoryDto {
    RecentRepositoryDto {
        name: display.rsplit('/').next().unwrap_or(display).into(),
        environment: EnvironmentDto::Native,
        path: path(display),
        last_opened_at,
    }
}

fn recent(display: &str, distro: &str, last_opened_at: u64) -> RecentRepositoryDto {
    RecentRepositoryDto {
        environment: EnvironmentDto::Wsl {
            distro: distro.into(),
        },
        ..entry(display, last_opened_at)
    }
}

fn displays(entries: Vec<RecentRepositoryDto>) -> Vec<String> {
    entries
        .into_iter()
        .map(|entry| entry.path.display)
        .collect()
}

#[test]
fn keeps_at_most_ten_entries_most_recent_first() {
    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path());
    for number in 0..12 {
        store
            .record(entry(&format!("/repo/{number}"), number))
            .unwrap();
    }
    let list = store.list();
    assert_eq!(list.len(), MAX_RECENT_REPOSITORIES);
    assert_eq!(MAX_RECENT_REPOSITORIES, 10);
    let expected: Vec<_> = (2..12)
        .rev()
        .map(|number| format!("/repo/{number}"))
        .collect();
    assert_eq!(displays(store.list()), expected);
    let times: Vec<_> = list.iter().map(|entry| entry.last_opened_at).collect();
    let mut descending = times.clone();
    descending.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(times, descending);
}

#[test]
fn reopening_moves_the_entry_to_the_top_without_duplicating_it() {
    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path());
    for (display, time) in [("/repo/a", 1), ("/repo/b", 2), ("/repo/c", 3)] {
        store.record(entry(display, time)).unwrap();
    }
    assert_eq!(displays(store.list()), ["/repo/c", "/repo/b", "/repo/a"]);
    store.record(entry("/repo/a", 4)).unwrap();
    let list = store.list();
    assert_eq!(displays(list.clone()), ["/repo/a", "/repo/c", "/repo/b"]);
    assert_eq!(list[0].last_opened_at, 4);
    // Opening it again does not add an entry, whatever its time.
    store.record(entry("/repo/a", 5)).unwrap();
    assert_eq!(displays(store.list()), ["/repo/a", "/repo/c", "/repo/b"]);
}

#[test]
fn the_identity_is_the_environment_and_the_path() {
    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path());
    store.record(entry("/repo/a", 1)).unwrap();
    // The same Linux path in a distribution is another repository.
    store.record(recent("/repo/a", "Debian", 2)).unwrap();
    store.record(recent("/repo/a", "Ubuntu", 3)).unwrap();
    let list = store.list();
    assert_eq!(list.len(), 3);
    assert_eq!(
        list[0].environment,
        EnvironmentDto::Wsl {
            distro: "Ubuntu".into()
        }
    );
    // Reopening one of them moves that one only.
    store.record(recent("/repo/a", "Debian", 4)).unwrap();
    let list = store.list();
    assert_eq!(list.len(), 3);
    assert_eq!(
        list[0].environment,
        EnvironmentDto::Wsl {
            distro: "Debian".into()
        }
    );
    assert_eq!(
        list[1].environment,
        EnvironmentDto::Wsl {
            distro: "Ubuntu".into()
        }
    );
    assert_eq!(list[2].environment, EnvironmentDto::Native);
}

#[test]
fn the_list_is_one_file_inside_the_app_data_directory() {
    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path());
    assert_eq!(
        store.path(),
        Some(temp.path().join("recent-repositories.json").as_path())
    );
    assert!(store.list().is_empty());
    // Reading never creates the file, and a store without a directory writes nothing.
    assert_eq!(temp.entries(), Vec::<String>::new());
    assert!(RecentStore::default().list().is_empty());
    RecentStore::default().record(entry("/repo/a", 1)).unwrap();
    store.record(entry("/repo/a", 1)).unwrap();
    assert_eq!(temp.entries(), ["recent-repositories.json"]);
    // What is on disk is the list, nothing else.
    let text = fs::read_to_string(store.path().unwrap()).unwrap();
    let written: Vec<RecentRepositoryDto> = serde_json::from_str(&text).unwrap();
    assert_eq!(written, store.list());
}

#[test]
fn the_app_data_directory_is_created_by_the_write() {
    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path().join("app data"));
    assert_eq!(
        store.path().map(Path::parent),
        Some(Some(temp.path().join("app data").as_path()))
    );
    // The directory is created by the write, and only then.
    assert!(!temp.path().join("app data").exists());
    store.record(entry("/repo/a", 1)).unwrap();
    assert!(temp
        .path()
        .join("app data")
        .join("recent-repositories.json")
        .is_file());
}

#[test]
fn a_missing_file_reads_as_an_empty_list() {
    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path().join("never-written"));
    assert!(store.list().is_empty());
    assert!(!temp.path().join("never-written").exists());
}

#[test]
fn a_corrupt_or_unreadable_file_reads_as_an_empty_list_and_is_replaced() {
    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path());
    let file = store.path().unwrap().to_path_buf();
    for corrupt in [
        // Not JSON at all (and not UTF-8).
        &b"\xff\xfe not json"[..],
        // JSON, but not a list.
        &br#"{"entries":[]}"#[..],
        // A list, but not of recent entries: an unknown environment.
        &br#"[{"name":"a","environment":{"kind":"docker"},"path":{"display":"/a","raw":"L2E="},"lastOpenedAt":1}]"#[..],
        // A list with a token in it: the whole file is unreadable, not half-read.
        &br#"[{"name":"a","environment":{"kind":"native"},"path":{"display":"/a","raw":"L2E="},"lastOpenedAt":1,"token":"s3cret"}]"#[..],
        &b""[..],
    ] {
        fs::write(&file, corrupt).unwrap();
        assert!(store.list().is_empty(), "accepted {:?}", String::from_utf8_lossy(corrupt));
    }
    // A corrupt file is replaced by the next write instead of blocking it.
    store.record(entry("/repo/a", 1)).unwrap();
    assert_eq!(displays(store.list()), ["/repo/a"]);
    // Unreadable: the file's place is a directory.
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(store.list().is_empty());
    assert!(store.record(entry("/repo/b", 2)).is_err());
    assert!(store.list().is_empty());
    assert_eq!(temp.entries(), ["recent-repositories.json"]);
}

#[test]
fn a_write_leaves_no_temporary_file_behind() {
    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path());
    store.record(entry("/repo/a", 1)).unwrap();
    assert_eq!(temp.entries(), ["recent-repositories.json"]);
    assert_eq!(displays(store.list()), ["/repo/a"]);
}

#[test]
fn a_failed_write_leaves_no_partial_file() {
    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path());
    let file = store.path().unwrap().to_path_buf();
    store.record(entry("/repo/a", 1)).unwrap();
    // The destination cannot be replaced: a directory stands in its place.
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(store.record(entry("/repo/b", 2)).is_err());
    // Nothing partial and no temporary file was left next to it.
    assert_eq!(temp.entries(), ["recent-repositories.json"]);
    assert!(store.list().is_empty());
}

#[cfg(unix)]
#[test]
fn a_failed_write_keeps_the_previous_list() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path());
    store.record(entry("/repo/a", 1)).unwrap();
    let before = fs::read_to_string(store.path().unwrap()).unwrap();
    fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let refused = store.record(entry("/repo/b", 2));
    fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(refused.is_err());
    // The old list is intact and no temporary file remains.
    assert_eq!(fs::read_to_string(store.path().unwrap()).unwrap(), before);
    assert_eq!(displays(store.list()), ["/repo/a"]);
    assert_eq!(temp.entries(), ["recent-repositories.json"]);
    // And the store works again once the directory allows writing.
    store.record(entry("/repo/b", 2)).unwrap();
    assert_eq!(displays(store.list()), ["/repo/b", "/repo/a"]);
}

#[test]
fn opens_recorded_at_the_same_time_all_reach_the_file() {
    let temp = TempDir::new();
    let store = RecentStore::in_directory(temp.path());
    // Every thread records one repository, all at once: the read and the write are one
    // step, so no open's entry replaces another's (D6, D13). A lost entry is a lost
    // repository in the list.
    let barrier = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for number in 0..8 {
            let (store, barrier) = (&store, &barrier);
            scope.spawn(move || {
                barrier.wait();
                store
                    .record(entry(&format!("/repo/{number}"), number))
                    .unwrap();
            });
        }
    });
    let mut written = displays(store.list());
    written.sort();
    let expected: Vec<String> = (0..8).map(|number| format!("/repo/{number}")).collect();
    assert_eq!(written, expected);
    // And the file is still exactly the list, with no temporary file next to it.
    assert_eq!(temp.entries(), ["recent-repositories.json"]);
    let text = fs::read_to_string(store.path().unwrap()).unwrap();
    let on_disk: Vec<RecentRepositoryDto> = serde_json::from_str(&text).unwrap();
    assert_eq!(on_disk, store.list());
}

#[test]
fn the_time_is_milliseconds_since_the_epoch() {
    let now = now_ms();
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    assert!(u128::from(now) <= since_epoch);
    // This test runs well after 2020 and before it is a second off.
    assert!(now > 1_577_836_800_000);
}

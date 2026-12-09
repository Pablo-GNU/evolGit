//! The minimal write guard (D6, D7): what a write is checked against right
//! before it runs, and the wait for Git's `index.lock`.
//!
//! A [`WriteSnapshot`] is HEAD plus the staged set, taken from one `status`
//! read. Row 9 (watchers, drift recheck for other writes) reuses and extends
//! this module; nothing here watches anything. EvolGit never deletes the lock.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use evolgit_git::{
    path::GitPath,
    status::{BranchHead, ChangeKind, StatusEntry, StatusReport},
    CancelToken,
};

/// HEAD as `status` reports it: the branch (or detached) and its commit;
/// `oid` is `None` on an unborn branch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HeadSnapshot {
    pub head: BranchHead,
    pub oid: Option<String>,
}

/// One staged path as the index holds it.
#[derive(Clone, Debug, Eq, PartialEq)]
struct StagedEntry {
    original_path: Option<GitPath>,
    mode: u32,
    oid: String,
}

/// HEAD and the staged set (paths, modes, object ids) at one moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WriteSnapshot {
    head: HeadSnapshot,
    staged: BTreeMap<GitPath, StagedEntry>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HeadChange {
    pub before: HeadSnapshot,
    pub after: HeadSnapshot,
}

/// What differs between a reviewed snapshot and the current one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnapshotDrift {
    pub head: Option<HeadChange>,
    pub staged_added: Vec<GitPath>,
    pub staged_removed: Vec<GitPath>,
    /// Staged before and now, with another mode, object id or rename source.
    pub staged_changed: Vec<GitPath>,
}

impl WriteSnapshot {
    pub fn from_status(report: &StatusReport) -> Self {
        let mut staged = BTreeMap::new();
        for entry in &report.entries {
            let (path, original_path, index, mode, oid) = match entry {
                StatusEntry::Ordinary {
                    xy,
                    modes,
                    oids,
                    path,
                    ..
                } => (path, None, xy.index, modes[1], &oids[1]),
                StatusEntry::Renamed {
                    xy,
                    modes,
                    oids,
                    path,
                    original_path,
                    ..
                } => (path, Some(original_path), xy.index, modes[1], &oids[1]),
                StatusEntry::Unmerged {
                    xy,
                    modes,
                    oids,
                    path,
                    ..
                } => (path, None, xy.index, modes[1], &oids[1]),
                StatusEntry::Untracked { .. } | StatusEntry::Ignored { .. } => continue,
            };
            if index == ChangeKind::Unmodified {
                continue;
            }
            staged.insert(
                path.clone(),
                StagedEntry {
                    original_path: original_path.cloned(),
                    mode,
                    oid: oid.clone(),
                },
            );
        }
        Self {
            head: HeadSnapshot {
                head: report.branch.head.clone(),
                oid: report.branch.oid.clone(),
            },
            staged,
        }
    }

    pub fn head(&self) -> &HeadSnapshot {
        &self.head
    }

    /// What changed from `self` (the reviewed state) to `current`; `None` when nothing did.
    pub fn drift(&self, current: &Self) -> Option<SnapshotDrift> {
        let head = (self.head != current.head).then(|| HeadChange {
            before: self.head.clone(),
            after: current.head.clone(),
        });
        let missing_from = |left: &Self, right: &Self| -> Vec<GitPath> {
            left.staged
                .keys()
                .filter(|path| !right.staged.contains_key(*path))
                .cloned()
                .collect()
        };
        let drift = SnapshotDrift {
            head,
            staged_added: missing_from(current, self),
            staged_removed: missing_from(self, current),
            staged_changed: self
                .staged
                .iter()
                .filter(|(path, entry)| current.staged.get(*path).is_some_and(|now| now != *entry))
                .map(|(path, _)| path.clone())
                .collect(),
        };
        let unchanged = drift.head.is_none()
            && drift.staged_added.is_empty()
            && drift.staged_removed.is_empty()
            && drift.staged_changed.is_empty();
        (!unchanged).then_some(drift)
    }
}

/// Waits between the checks of the lock: with the first check, five attempts
/// (the prototype's count; the delays are unverified).
pub const INDEX_LOCK_BACKOFF: [Duration; 4] = [
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
    Duration::from_millis(800),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LockWait {
    Free,
    /// Still present after the last attempt.
    Held,
    Cancelled,
}

/// Checks `lock` (Git's `index.lock`), sleeping through `backoff` while it
/// exists. Cancel ends the wait within one polling step. Never touches the file.
pub fn wait_for_index_lock(lock: &Path, backoff: &[Duration], cancel: &CancelToken) -> LockWait {
    const STEP: Duration = Duration::from_millis(20);
    let held = || fs::symlink_metadata(lock).is_ok();
    for delay in backoff {
        if cancel.is_cancelled() {
            return LockWait::Cancelled;
        }
        if !held() {
            return LockWait::Free;
        }
        let until = Instant::now() + *delay;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            if cancel.is_cancelled() {
                return LockWait::Cancelled;
            }
            thread::sleep(left.min(STEP));
        }
    }
    if cancel.is_cancelled() {
        LockWait::Cancelled
    } else if held() {
        LockWait::Held
    } else {
        LockWait::Free
    }
}

#[cfg(test)]
mod tests;

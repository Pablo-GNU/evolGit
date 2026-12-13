//! The minimal write guard (D6, D7): what a write is checked against right
//! before it runs, and the wait for Git's `index.lock`.
//!
//! A [`WriteSnapshot`] is HEAD plus the staged set, taken from one `status`
//! read. An operation context can also bind it to a worktree and its visible
//! working changes. Nothing here watches anything or deletes Git's lock.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use crate::{repository::StageIdentity, CoreError, RepositoryService};
use evolgit_git::{
    path::GitPath,
    status::{
        BranchHead, ChangeKind, Conflict, FileChange, StatusEntry, StatusGroups, StatusReport,
    },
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
    stage_review: Option<Arc<StageReview>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct StageReview {
    common_dir: GitPath,
    worktree: GitPath,
    // An unreadable path cannot authorize staging, but must not prevent
    // Commit or unrelated file actions. A deletion has its own identity.
    contents: BTreeMap<GitPath, Option<StageIdentity>>,
    unstaged: Vec<FileChange>,
    untracked: Vec<GitPath>,
    conflicted: Vec<Conflict>,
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

impl SnapshotDrift {
    /// The staged set differs, whatever HEAD did.
    pub fn index_changed(&self) -> bool {
        !(self.staged_added.is_empty()
            && self.staged_removed.is_empty()
            && self.staged_changed.is_empty())
    }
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
            stage_review: None,
        }
    }

    pub(crate) fn bind_stage_review(
        &mut self,
        service: &RepositoryService,
        common_dir: GitPath,
        worktree: GitPath,
        groups: &StatusGroups,
        dir: &Path,
    ) {
        let root = fs::canonicalize(dir).ok();
        let paths = groups
            .unstaged
            .iter()
            .flat_map(|change| {
                let source = change
                    .original_path
                    .as_ref()
                    .filter(|_| change.kind == ChangeKind::Renamed);
                std::iter::once(&change.path).chain(source)
            })
            .chain(&groups.untracked)
            .chain(groups.conflicted.iter().map(|entry| &entry.path));
        let contents = paths
            .map(|path| {
                let review = root
                    .as_ref()
                    .and_then(|root| service.stage_identity(root, path, None, false));
                (path.clone(), review)
            })
            .collect();
        self.stage_review = Some(Arc::new(StageReview {
            contents,
            common_dir,
            worktree,
            unstaged: groups.unstaged.clone(),
            untracked: groups.untracked.clone(),
            conflicted: groups.conflicted.clone(),
        }));
    }

    pub(crate) fn matches_target(&self, common_dir: &GitPath, worktree: &GitPath) -> bool {
        self.stage_review
            .as_ref()
            .is_some_and(|review| review.common_dir == *common_dir && review.worktree == *worktree)
    }

    /// Called only after validating the target. For a rename, git add
    /// receives both the destination and the original path.
    pub(crate) fn changed_stage_path(
        &self,
        service: &RepositoryService,
        dir: &Path,
        file: Option<&GitPath>,
        original: Option<&GitPath>,
        review_diff: bool,
    ) -> Result<Option<&GitPath>, CoreError> {
        let root = fs::canonicalize(dir).ok();
        let review = self
            .stage_review
            .as_ref()
            .ok_or(CoreError::StaleStageReview)?;
        for (path, before) in &review.contents {
            if file.is_some() && file != Some(path) && original != Some(path) {
                continue;
            }
            let unreadable = || CoreError::StageUnreadable { path: path.clone() };
            let expected = before.as_ref().ok_or_else(unreadable)?;
            let now = root
                .as_ref()
                .and_then(|root| service.stage_identity(root, path, Some(expected), review_diff))
                .ok_or_else(unreadable)?;
            if &now != expected {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    pub(crate) fn working_changes_match(
        &self,
        groups: &StatusGroups,
        path: Option<&GitPath>,
    ) -> bool {
        self.stage_review.as_ref().is_some_and(|review| {
            let in_scope = |candidate: &GitPath| path.is_none_or(|path| path == candidate);
            let changes = |change: &&FileChange| in_scope(&change.path);
            let files = |file: &&GitPath| in_scope(file);
            let conflicts = |conflict: &&Conflict| in_scope(&conflict.path);
            review
                .unstaged
                .iter()
                .filter(changes)
                .eq(groups.unstaged.iter().filter(changes))
                && review
                    .untracked
                    .iter()
                    .filter(files)
                    .eq(groups.untracked.iter().filter(files))
                && review
                    .conflicted
                    .iter()
                    .filter(conflicts)
                    .eq(groups.conflicted.iter().filter(conflicts))
        })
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

// The common directory gives aliases and linked worktrees one write slot,
// even across service instances. Git's own index lock handles other processes.
static ACTIVE_WRITES: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);

pub(crate) struct ActiveWrite(PathBuf);

impl ActiveWrite {
    pub(crate) fn begin(common_dir: PathBuf) -> Option<Self> {
        let acquired = ACTIVE_WRITES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(common_dir.clone());
        acquired.then(|| Self(common_dir))
    }
}

impl Drop for ActiveWrite {
    fn drop(&mut self) {
        ACTIVE_WRITES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.0);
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

/// One check that found the lock present: attempt `attempt` of `max`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LockAttempt {
    pub attempt: u32,
    pub max: u32,
}

/// [`wait_for_index_lock_with`] without a report of the attempts.
pub fn wait_for_index_lock(lock: &Path, backoff: &[Duration], cancel: &CancelToken) -> LockWait {
    wait_for_index_lock_with(lock, backoff, cancel, |_| {})
}

/// Checks `lock` (Git's `index.lock`), sleeping through `backoff` while it
/// exists, and calls `on_held` for each check that finds it there, so a
/// counter can be shown (`backoff.len() + 1` checks at most). Cancel ends the
/// wait within one polling step. Never touches the file.
pub fn wait_for_index_lock_with(
    lock: &Path,
    backoff: &[Duration],
    cancel: &CancelToken,
    mut on_held: impl FnMut(LockAttempt),
) -> LockWait {
    const STEP: Duration = Duration::from_millis(20);
    let max = u32::try_from(backoff.len() + 1).unwrap_or(u32::MAX);
    let held = || fs::symlink_metadata(lock).is_ok();
    for (attempt, delay) in (1..).zip(backoff) {
        if cancel.is_cancelled() {
            return LockWait::Cancelled;
        }
        if !held() {
            return LockWait::Free;
        }
        on_held(LockAttempt { attempt, max });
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
        on_held(LockAttempt { attempt: max, max });
        LockWait::Held
    } else {
        LockWait::Free
    }
}

#[cfg(test)]
mod tests;

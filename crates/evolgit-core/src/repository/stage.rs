//! Stage and unstage in one registered worktree without writing checkout bytes.

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

pub use evolgit_git::runner::StageDirection;
use evolgit_git::{
    path::GitPath,
    status::{ChangeKind, StatusGroups},
    CancelToken, GitError,
};

use super::{
    canonical,
    diff::{not_a_change, relative_path},
    discard::{check_ancestors, regular_fingerprint, Fingerprint},
    native_git_path, DiffContent, DiffSide, Repository, RepositoryService, WorktreeStatus,
};
use crate::{
    wait_for_index_lock_with, CoreError, LockAttempt, LockWait, WriteSnapshot, INDEX_LOCK_BACKOFF,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StageScope {
    All,
    File(GitPath),
    Hunk {
        path: GitPath,
        /// Zero-based index in the reviewed patch's hunk list.
        index: usize,
        /// The `hunk_review` returned by `worktree_diff` for this side.
        review: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StageEvent<'a> {
    WaitingForLock {
        attempt: LockAttempt,
        path: &'a Path,
    },
    /// The first reviewed bulk target whose working bytes no longer match.
    Changed { path: &'a GitPath },
    /// Git lost the lock race during the write; it will not be replayed.
    WriteLocked { path: &'a Path },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum StageIdentity {
    Missing,
    Link(OsString),
    // An unborn embedded checkout has no object to add. If still unborn,
    // let Git refuse with its own diagnostic instead of reporting access failure.
    Gitlink(Option<String>),
    Bytes(Fingerprint),
    #[cfg(unix)]
    Stat {
        stamp: FileStamp,
        // A collapsed entry costs only a stat. Once its diff is reviewed,
        // retain the digest so a timestamp-only change can be distinguished
        // from unreviewed content. Never replace the reviewed digest.
        reviewed: std::sync::OnceLock<Fingerprint>,
    },
}

#[cfg(unix)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FileStamp {
    device: u64,
    inode: u64,
    mode: u32,
    size: u64,
    modified: std::time::SystemTime,
    changed: (i64, i64),
}

impl RepositoryService {
    /// Capture only what add can record. Never traverse a symlink ancestor,
    /// or let Git discover the enclosing checkout for a directory target.
    pub(crate) fn stage_identity(
        &self,
        root: &Path,
        path: &GitPath,
        _previous: Option<&StageIdentity>,
        _review_diff: bool,
    ) -> Option<StageIdentity> {
        // Strip the trailing slash Git gives an untracked embedded repository:
        // lstat with a trailing slash would follow a substituted leaf symlink.
        let relative: PathBuf = relative_path(path).ok()?.components().collect();
        let file = root.join(relative);
        check_ancestors(&file).ok()?;
        let meta = match fs::symlink_metadata(&file) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Some(StageIdentity::Missing)
            }
            Err(_) => return None,
        };
        if meta.is_symlink() {
            return Some(StageIdentity::Link(
                fs::read_link(file).ok()?.into_os_string(),
            ));
        }
        if fs::canonicalize(&file).ok()? != file {
            return None;
        }
        if meta.is_dir() {
            let top = self
                .rev_parse_path(&file, evolgit_git::RevParseQuery::ShowToplevel)
                .ok()?;
            if canonical(&top)? != file {
                return None;
            }
            return Some(StageIdentity::Gitlink(
                self.runner.tip_commit(&file).ok()?.map(|tip| tip.sha),
            ));
        }
        if !meta.is_file() {
            return None;
        }
        // Keep the original kind through the recheck. A racy review must
        // still compare bytes even after its timestamp has aged.
        #[cfg(unix)]
        if !matches!(_previous, Some(StageIdentity::Bytes(_)))
            && crate::classify_location(&root.to_string_lossy())
                != crate::LocationKind::WindowsMountedInWsl
        {
            let stamp = stable_stamp(&meta);
            if let Some(
                previous @ StageIdentity::Stat {
                    stamp: original,
                    reviewed,
                },
            ) = _previous
            {
                if stamp.as_ref() != Some(original) {
                    let bytes = regular_fingerprint(&file, &meta).ok()?;
                    return Some(if reviewed.get() == Some(&bytes) {
                        previous.clone()
                    } else {
                        StageIdentity::Bytes(bytes)
                    });
                }
                if _review_diff && reviewed.get().is_none() {
                    let bytes = regular_fingerprint(&file, &meta).ok()?;
                    if reviewed.get_or_init(|| bytes.clone()) != &bytes {
                        return None;
                    }
                    return Some(previous.clone());
                }
            }
            if let Some(stamp) = stamp {
                let opened = fs::File::open(&file).ok()?.metadata().ok()?;
                if !super::discard::same_file(&meta, &opened) {
                    return None;
                }
                return Some(match _previous {
                    Some(previous @ StageIdentity::Stat { .. }) => previous.clone(),
                    _ => StageIdentity::Stat {
                        stamp,
                        reviewed: Default::default(),
                    },
                });
            }
        }
        regular_fingerprint(&file, &meta)
            .ok()
            .map(StageIdentity::Bytes)
    }

    /// Update the selected index and return its fresh status. The snapshot is
    /// the one in `commit_context`; hunks additionally verify the exact diff
    /// shown by `worktree_diff`. Git's lock does not make the recheck and
    /// write atomic with respect to other processes.
    pub fn worktree_stage(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
        direction: StageDirection,
        scope: &StageScope,
        snapshot: &WriteSnapshot,
        mut on_event: impl FnMut(StageEvent<'_>),
    ) -> Result<WorktreeStatus, CoreError> {
        let entry = self.resolve_worktree(repo, worktree_path)?;
        let worktree = &entry.worktree.path;
        if !snapshot.matches_target(&repo.common_dir, worktree) {
            return Err(CoreError::StaleStageReview);
        }
        let dir = native_git_path(worktree)?;
        let _write = self.begin_write(repo)?;
        let lock_path = self.index_lock_path(&dir)?;
        // Staging is a synchronous action with no cancellation entry point.
        if wait_for_index_lock_with(
            &lock_path,
            &INDEX_LOCK_BACKOFF,
            &CancelToken::new(),
            |attempt| {
                on_event(StageEvent::WaitingForLock {
                    attempt,
                    path: &lock_path,
                })
            },
        ) == LockWait::Held
        {
            return Err(CoreError::IndexLocked { lock_path });
        }
        // A checkout may have moved or been replaced during the wait. An
        // equal HEAD and status in another repository do not authorize a write.
        if !self.is_registered_checkout(repo, &entry.worktree, &dir) {
            return Err(CoreError::WorktreeMissing {
                path: worktree.clone(),
            });
        }

        let report = self.status_report(&dir)?;
        if snapshot
            .drift(&WriteSnapshot::from_status(&report))
            .is_some()
        {
            return Err(CoreError::StaleStageReview);
        }
        let groups = report.groups();
        if direction == StageDirection::Stage {
            let path = match scope {
                StageScope::All => {
                    // Report the affected path even when an edit also changed
                    // status membership (for example a recreated deletion).
                    if let Some(path) =
                        snapshot.changed_stage_path(self, &dir, None, None, false)?
                    {
                        on_event(StageEvent::Changed { path });
                        return Err(CoreError::StaleStageReview);
                    }
                    None
                }
                StageScope::File(path) | StageScope::Hunk { path, .. } => Some(path),
            };
            if !snapshot.working_changes_match(&groups, path) {
                return Err(CoreError::StaleStageReview);
            }
        }

        let unborn = report.branch.oid.is_none();
        let write = match scope {
            StageScope::All => self.runner.stage_paths(&dir, direction, None, None, unborn),
            StageScope::File(path) => {
                let relative = relative_path(path)?;
                let source = file_source(&groups, direction, path)?;
                if direction == StageDirection::Stage
                    && snapshot
                        .changed_stage_path(self, &dir, Some(path), source, false)?
                        .is_some()
                {
                    return Err(CoreError::StaleStageReview);
                }
                let original = source.map(relative_path).transpose()?;
                self.runner.stage_paths(
                    &dir,
                    direction,
                    Some(&relative),
                    original.as_deref(),
                    unborn,
                )
            }
            StageScope::Hunk {
                path,
                index,
                review,
            } => {
                relative_path(path)?;
                let side = match direction {
                    StageDirection::Stage => DiffSide::Unstaged,
                    StageDirection::Unstage => DiffSide::Staged,
                };
                let diff = self
                    .diff_from_status(worktree, &groups, side, path)
                    .map_err(|error| {
                        if matches!(error, CoreError::InvalidPath { .. }) {
                            CoreError::StaleStageReview
                        } else {
                            error
                        }
                    })?;
                let DiffContent::Patch { header, hunks } = diff.content else {
                    return Err(CoreError::StaleStageReview);
                };
                if diff.hunk_review.as_ref() != Some(review) {
                    return Err(CoreError::StaleStageReview);
                }
                let hunk = hunks.get(*index).ok_or(CoreError::StaleStageReview)?;
                let patch = [header.as_bytes(), hunk.text.as_bytes()].concat();
                self.runner.apply_index_hunk(&dir, direction, patch)
            }
        };
        write.map_err(|error| {
            if index_lock_collision(&error, &lock_path) {
                on_event(StageEvent::WriteLocked { path: &lock_path });
                CoreError::IndexLocked { lock_path }
            } else {
                error.into()
            }
        })?;
        let refreshed = self
            .status_report(&dir)
            .map_err(|cause| CoreError::IndexRefreshFailed(Box::new(cause)))?;
        Ok(WorktreeStatus::from_report(refreshed, entry))
    }
}

// A caller can restore mtime, but not Unix ctime. Use both plus file
// identity only outside the two-second coarse-filesystem race window.
// On Windows std exposes creation time, not change time: compare bytes.
#[cfg(unix)]
fn stable_stamp(meta: &fs::Metadata) -> Option<FileStamp> {
    use std::{
        os::unix::fs::MetadataExt,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    let cutoff = SystemTime::now().checked_sub(Duration::from_secs(2))?;
    let modified = meta.modified().ok()?;
    if modified >= cutoff
        || meta.ctime() >= i64::try_from(cutoff.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?
    {
        return None;
    }
    Some(FileStamp {
        device: meta.dev(),
        inode: meta.ino(),
        mode: meta.mode(),
        size: meta.len(),
        modified,
        changed: (meta.ctime(), meta.ctime_nsec()),
    })
}

// Git can lose the race for the index lock after our wait. Match its C-locale
// diagnostic for this index, not just "File exists" or the lock's presence
// (the other writer can release it before we handle the result).
pub(super) fn index_lock_collision(error: &GitError, lock_path: &Path) -> bool {
    let GitError::CommandFailed { stderr, .. } = error else {
        return false;
    };
    let path = lock_path.to_string_lossy();
    let path = if cfg!(windows) {
        path.replace('\\', "/").into()
    } else {
        path
    };
    let message = format!("Unable to create '{path}': File exists.");
    ["fatal: ", "error: "].into_iter().any(|prefix| {
        let line = format!("{prefix}{message}");
        stderr.starts_with(&line) || stderr.contains(&format!("\n{line}"))
    })
}

/// A rename is one file action on both paths. A copy changes only the
/// destination: its source can have an independent modification.
fn file_source<'a>(
    groups: &'a StatusGroups,
    direction: StageDirection,
    path: &GitPath,
) -> Result<Option<&'a GitPath>, CoreError> {
    let changes = match direction {
        StageDirection::Stage => &groups.unstaged,
        StageDirection::Unstage => &groups.staged,
    };
    if let Some(change) = changes.iter().find(|change| change.path == *path) {
        return Ok(if change.kind == ChangeKind::Renamed {
            change.original_path.as_ref()
        } else {
            None
        });
    }
    if direction == StageDirection::Stage
        && (groups.untracked.contains(path)
            || groups.conflicted.iter().any(|entry| entry.path == *path))
    {
        return Ok(None);
    }
    Err(not_a_change())
}

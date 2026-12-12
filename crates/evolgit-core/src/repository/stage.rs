//! Stage and unstage in one registered worktree without writing checkout bytes.

use std::path::Path;

pub use evolgit_git::runner::StageDirection;
use evolgit_git::{
    path::GitPath,
    status::{ChangeKind, StatusGroups},
    CancelToken, GitError,
};

use super::{
    diff::{not_a_change, relative_path},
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

impl RepositoryService {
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
        mut on_lock: impl FnMut(LockAttempt, &Path),
    ) -> Result<WorktreeStatus, CoreError> {
        let entry = self.resolve_worktree(repo, worktree_path)?;
        let worktree = &entry.worktree.path;
        if !snapshot.matches_target(&repo.common_dir, worktree) {
            return Err(CoreError::StaleStageReview);
        }
        let dir = native_git_path(worktree)?;
        let _write = self.begin_write(repo)?;
        let lock_path = self.index_lock_path(&dir)?;
        let mut next_attempt = 1;
        // Staging is a synchronous action with no cancellation entry point.
        if wait_for_index_lock_with(
            &lock_path,
            &INDEX_LOCK_BACKOFF,
            &CancelToken::new(),
            |attempt| {
                next_attempt = attempt.attempt + 1;
                on_lock(attempt, &lock_path);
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
                StageScope::All => None,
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
                let original = file_source(&groups, direction, path)?
                    .map(relative_path)
                    .transpose()?;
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
                // A free preflight leaves at least one attempt. Report the
                // failed Git acquisition without replaying the reviewed write.
                on_lock(
                    LockAttempt {
                        attempt: next_attempt,
                        max: INDEX_LOCK_BACKOFF.len() as u32 + 1,
                    },
                    &lock_path,
                );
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

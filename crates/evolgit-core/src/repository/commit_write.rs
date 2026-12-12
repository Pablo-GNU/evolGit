//! The commit write path of [`RepositoryService`]: the side-effect-free
//! preview (D3) and the guarded commit (D6, D7, D9).

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use evolgit_git::{
    path::GitPath,
    status::{parse_status, StatusReport},
    CancelToken, CommitError, CommitPlan, CommitStatus, OutputChunk, RetainedOutput, RevParseQuery,
};

use super::{native_git_path, Repository, RepositoryKind, RepositoryService};
use crate::{
    write_guard::{wait_for_index_lock_with, LockWait, WriteSnapshot, INDEX_LOCK_BACKOFF},
    CoreError,
};

/// The command a commit would run, for display only. It is never executed
/// and never given to a shell: [`CommitRunner`](evolgit_git::CommitRunner)
/// builds its argument array from the same plan, so `argv` is what runs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitPreview {
    /// The arguments after the program, exactly as the commit would pass them.
    pub argv: Vec<OsString>,
    /// `git` and `argv` with shell-style quoting, for reading only.
    pub command: String,
    /// The message, which travels on stdin (`-F -`) and is not part of `argv`.
    pub message: String,
}

pub type Head = Result<Option<String>, CoreError>;

/// `head` is HEAD read after the run (`None`: unborn); a failed read never replaces the
/// outcome. `head_moved` (`None`: unreadable) is not proof this invocation made a commit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommitResult {
    Committed {
        /// HEAD after the commit.
        head: Head,
        /// Cancel was requested but part of the process tree may still run
        /// (a hook process): the commit was made anyway.
        cancel_incomplete: bool,
    },
    /// Git or a hook refused; `code` is `None` when a signal ended Git.
    Failed { code: Option<i32> },
    /// Cancel stopped the process tree; `head` is HEAD read afterwards.
    Cancelled {
        head: Head,
        head_moved: Option<bool>,
    },
    /// Cancel left part of the process tree alive; `head` is HEAD read afterwards.
    CancelIncomplete {
        head: Head,
        head_moved: Option<bool>,
    },
    /// A reword committed but a hook changed the tree. Nothing is undone.
    RewordChangedTree { new_head: String },
}

/// What a running commit tells the caller, in order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommitEvent {
    /// Output of Git or a hook.
    Output(OutputChunk),
    /// `index.lock` exists: attempt `attempt` of `max` to find it gone. The
    /// last one is followed by `index_locked`; EvolGit never removes the lock.
    WaitingForLock {
        attempt: u32,
        max: u32,
        path: PathBuf,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitReport {
    pub result: CommitResult,
    /// The retained tail of Git's and the hooks' output.
    pub output: RetainedOutput,
    /// After a cancel only (`None` otherwise or when unreadable): the staged
    /// set differs from the snapshot, for example because a hook staged files.
    pub index_changed: Option<bool>,
    /// A reword was committed but the tree could not be read afterwards, so
    /// whether a hook changed it is unknown.
    pub tree_check_failed: bool,
}

impl RepositoryService {
    /// The command `commit` would run for `plan` in `worktree_path`. Runs no
    /// commit and touches no file; the path is checked as `commit` checks it
    /// (a read-only `git worktree list`).
    pub fn commit_preview(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
        plan: &CommitPlan,
    ) -> Result<CommitPreview, CoreError> {
        if repo.kind == RepositoryKind::Bare {
            return Err(CoreError::BareRepositoryHasNoWorkTree);
        }
        plan.validate().map_err(CoreError::InvalidCommitPlan)?;
        let entry = self.resolve_worktree(repo, worktree_path)?;
        let dir = native_git_path(&entry.worktree.path)?;
        let argv = self
            .commit_runner
            .argv(&dir, plan)
            .map_err(CoreError::InvalidCommitPlan)?;
        // What goes to stdin: the message with the co-author lines.
        let message = plan.final_message().map_err(CoreError::InvalidCommitPlan)?;
        let command = std::iter::once("git".to_owned())
            .chain(argv.iter().map(|arg| shell_quote(&arg.to_string_lossy())))
            .collect::<Vec<_>>()
            .join(" ");
        Ok(CommitPreview {
            argv,
            command,
            message,
        })
    }

    /// Commits the staged set of a worktree if it is still what the user
    /// reviewed in `snapshot` (the one in the [`CommitContext`](crate::CommitContext)).
    ///
    /// Refused before anything is written: an invalid plan, an unset identity
    /// (`identity_unset`), `index.lock` still present after the bounded
    /// retries (`index_locked`; the file is never touched) and HEAD or the
    /// staged set differing from `snapshot` (`stale_snapshot`). The check and
    /// the commit are not atomic; Git's own lock bounds what remains.
    pub fn commit(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
        plan: &CommitPlan,
        snapshot: &WriteSnapshot,
        cancel: &CancelToken,
        mut on_output: impl FnMut(OutputChunk),
    ) -> Result<CommitReport, CoreError> {
        self.commit_with_events(repo, worktree_path, plan, snapshot, cancel, |event| {
            if let CommitEvent::Output(chunk) = event {
                on_output(chunk);
            }
        })
    }

    /// [`commit`](Self::commit), also reporting each wait for `index.lock`
    /// ([`CommitEvent::WaitingForLock`]) so a retry counter can be shown.
    pub fn commit_with_events(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
        plan: &CommitPlan,
        snapshot: &WriteSnapshot,
        cancel: &CancelToken,
        mut on_event: impl FnMut(CommitEvent),
    ) -> Result<CommitReport, CoreError> {
        plan.validate().map_err(CoreError::InvalidCommitPlan)?;
        let entry = self.resolve_worktree(repo, worktree_path)?;
        let dir = native_git_path(&entry.worktree.path)?;
        self.git_identity(&dir)??;

        let git_dir = self.rev_parse_path(&dir, RevParseQuery::GitDir)?;
        let lock_path = native_git_path(&git_dir)?.join("index.lock");
        let wait = wait_for_index_lock_with(&lock_path, &INDEX_LOCK_BACKOFF, cancel, |held| {
            on_event(CommitEvent::WaitingForLock {
                attempt: held.attempt,
                max: held.max,
                path: lock_path.clone(),
            });
        });
        match wait {
            LockWait::Free => {}
            LockWait::Held => return Err(CoreError::IndexLocked { lock_path }),
            // Nothing ran, but anything may have moved HEAD or the index meanwhile: read them.
            LockWait::Cancelled => {
                return Ok(self.observe(
                    &dir,
                    snapshot,
                    CommitStatus::Cancelled,
                    false,
                    RetainedOutput::default(),
                    false,
                ));
            }
        }
        let current = WriteSnapshot::from_status(&self.status_report(&dir)?);
        if let Some(drift) = snapshot.drift(&current) {
            return Err(CoreError::StaleSnapshot {
                drift: Box::new(drift),
            });
        }

        let outcome = self
            .commit_runner
            .commit(&dir, plan, cancel, |chunk| {
                on_event(CommitEvent::Output(chunk));
            })
            .map_err(|error| match error {
                CommitError::Plan(error) => CoreError::InvalidCommitPlan(error),
                CommitError::Git(error) => error.into(),
                other => CoreError::GitFailed {
                    code: None,
                    stderr: other.to_string(),
                },
            })?;
        Ok(self.observe(
            &dir,
            snapshot,
            outcome.status,
            outcome.cancel_incomplete,
            outcome.output,
            outcome.tree_check_failed,
        ))
    }

    /// Reads what the run left behind (HEAD for the outcomes that report it,
    /// and the staged set after a cancel) and builds the report. The write
    /// outcome stands whatever the reads find.
    fn observe(
        &self,
        dir: &Path,
        snapshot: &WriteSnapshot,
        status: CommitStatus,
        cancel_incomplete: bool,
        output: RetainedOutput,
        tree_check_failed: bool,
    ) -> CommitReport {
        let mut staged_now = None;
        let result = map_status(
            status,
            cancel_incomplete,
            snapshot.head().oid.as_deref(),
            || {
                let report = self.status_report(dir)?;
                staged_now = Some(WriteSnapshot::from_status(&report));
                Ok(report.branch.oid)
            },
        );
        let cancelled = matches!(
            result,
            CommitResult::Cancelled { .. } | CommitResult::CancelIncomplete { .. }
        );
        let index_changed = staged_now.filter(|_| cancelled).map(|now| {
            snapshot
                .drift(&now)
                .is_some_and(|drift| drift.index_changed())
        });
        CommitReport {
            result,
            output,
            index_changed,
            tree_check_failed,
        }
    }

    fn status_report(&self, dir: &Path) -> Result<StatusReport, CoreError> {
        let output = self.runner.status(dir)?;
        parse_status(&output.stdout).map_err(CoreError::ParseStatus)
    }
}

/// `before` is HEAD when the commit started; `read_head` reads it once the run
/// ended, and only the outcomes that report HEAD call it.
fn map_status(
    status: CommitStatus,
    cancel_incomplete: bool,
    before: Option<&str>,
    read_head: impl FnOnce() -> Head,
) -> CommitResult {
    let moved = |head: &Head| head.as_ref().ok().map(|head| head.as_deref() != before);
    match status {
        CommitStatus::Committed => CommitResult::Committed {
            head: read_head(),
            cancel_incomplete,
        },
        CommitStatus::Failed { code } => CommitResult::Failed { code },
        CommitStatus::Cancelled => {
            let head = read_head();
            let head_moved = moved(&head);
            CommitResult::Cancelled { head, head_moved }
        }
        CommitStatus::CancelIncomplete => {
            let head = read_head();
            let head_moved = moved(&head);
            CommitResult::CancelIncomplete { head, head_moved }
        }
        CommitStatus::RewordChangedTree { new_head } => {
            CommitResult::RewordChangedTree { new_head }
        }
    }
}

/// Shell-style quoting so a reader can follow the command; nothing runs it.
fn shell_quote(arg: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "_@%+=:,./-".contains(c);
    if !arg.is_empty() && arg.chars().all(plain) {
        return arg.to_owned();
    }
    format!("'{}'", arg.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests;

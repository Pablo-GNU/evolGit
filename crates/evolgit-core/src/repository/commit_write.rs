//! The commit write path of [`RepositoryService`]: the side-effect-free
//! preview (D3) and the guarded commit (D6, D7, D9).

use std::ffi::OsString;

use evolgit_git::{
    path::GitPath,
    status::{parse_status, StatusReport},
    CancelToken, CommitError, CommitPlan, CommitStatus, OutputChunk, RetainedOutput, RevParseQuery,
};

use super::{native_git_path, normalize_git_path, Repository, RepositoryKind, RepositoryService};
use crate::{
    commit_context::IdentityUnset,
    write_guard::{wait_for_index_lock, LockWait, WriteSnapshot, INDEX_LOCK_BACKOFF},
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitReport {
    pub result: CommitResult,
    /// The retained tail of Git's and the hooks' output.
    pub output: RetainedOutput,
}

impl RepositoryService {
    /// The command `commit` would run for `plan` in `worktree_path`. Runs no
    /// process and touches no file; the path is validated again when committing.
    pub fn commit_preview(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
        plan: &CommitPlan,
    ) -> Result<CommitPreview, CoreError> {
        if repo.kind == RepositoryKind::Bare {
            return Err(CoreError::BareRepositoryHasNoWorkTree);
        }
        let dir = native_git_path(&normalize_git_path(worktree_path.as_bytes()))?;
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
        on_output: impl FnMut(OutputChunk),
    ) -> Result<CommitReport, CoreError> {
        plan.validate().map_err(CoreError::InvalidCommitPlan)?;
        let entry = self.resolve_worktree(repo, worktree_path)?;
        let dir = native_git_path(&entry.worktree.path)?;
        let identity = self.runner.identity(&dir)?;
        if identity.name.is_none() || identity.email.is_none() {
            return Err(IdentityUnset {
                missing_name: identity.name.is_none(),
                missing_email: identity.email.is_none(),
            }
            .into());
        }

        let git_dir = self.rev_parse_path(&dir, RevParseQuery::GitDir)?;
        let lock_path = native_git_path(&git_dir)?.join("index.lock");
        match wait_for_index_lock(&lock_path, &INDEX_LOCK_BACKOFF, cancel) {
            LockWait::Free => {}
            LockWait::Held => return Err(CoreError::IndexLocked { lock_path }),
            // Nothing ran, but anything may have moved HEAD meanwhile: read it.
            LockWait::Cancelled => {
                let before = snapshot.head().oid.as_deref();
                return Ok(CommitReport {
                    result: map_status(CommitStatus::Cancelled, false, before, || {
                        self.status_report(&dir).map(|report| report.branch.oid)
                    }),
                    output: RetainedOutput::default(),
                });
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
            .commit(&dir, plan, cancel, on_output)
            .map_err(|error| match error {
                CommitError::Plan(error) => CoreError::InvalidCommitPlan(error),
                CommitError::Git(error) => error.into(),
                other => CoreError::GitFailed {
                    code: None,
                    stderr: other.to_string(),
                },
            })?;
        let before = snapshot.head().oid.as_deref();
        let result = map_status(outcome.status, outcome.cancel_incomplete, before, || {
            self.status_report(&dir).map(|report| report.branch.oid)
        });
        Ok(CommitReport {
            result,
            output: outcome.output,
        })
    }

    fn status_report(&self, dir: &std::path::Path) -> Result<StatusReport, CoreError> {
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

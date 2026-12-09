//! The commit write path of [`RepositoryService`]: the side-effect-free
//! preview (D3) and the guarded commit (D6, D7, D9).

use std::ffi::OsString;

use evolgit_git::{
    path::GitPath,
    status::{parse_status, StatusReport},
    CancelToken, CommitError, CommitPlan, CommitStatus, GitError, OutputChunk, RetainedOutput,
    RevParseQuery,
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommitResult {
    Committed {
        /// HEAD after the commit.
        head: String,
    },
    /// Git or a hook refused; `code` is `None` when a signal ended Git.
    Failed { code: Option<i32> },
    /// Cancel stopped the process tree; `head` is HEAD read afterwards.
    Cancelled {
        commit_created: bool,
        head: Option<String>,
    },
    /// Cancel left part of the process tree alive; `head` is HEAD read afterwards.
    CancelIncomplete {
        commit_created: bool,
        head: Option<String>,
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
        let command = std::iter::once("git".to_owned())
            .chain(argv.iter().map(|arg| shell_quote(&arg.to_string_lossy())))
            .collect::<Vec<_>>()
            .join(" ");
        Ok(CommitPreview {
            argv,
            command,
            message: plan.message.clone(),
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
            // Nothing ran: HEAD is what the snapshot says.
            LockWait::Cancelled => {
                return Ok(CommitReport {
                    result: CommitResult::Cancelled {
                        commit_created: false,
                        head: snapshot.head().oid.clone(),
                    },
                    output: RetainedOutput::default(),
                })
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
        let after = match outcome.status {
            CommitStatus::Failed { .. } | CommitStatus::RewordChangedTree { .. } => None,
            _ => self.status_report(&dir)?.branch.oid,
        };
        Ok(CommitReport {
            result: map_status(outcome.status, snapshot.head().oid.as_deref(), after)?,
            output: outcome.output,
        })
    }

    fn status_report(&self, dir: &std::path::Path) -> Result<StatusReport, CoreError> {
        let output = self.runner.status(dir)?;
        parse_status(&output.stdout).map_err(CoreError::ParseStatus)
    }
}

/// `before` is HEAD when the commit started; `after` HEAD read once it ended
/// (not read for a refused commit or a reword).
fn map_status(
    status: CommitStatus,
    before: Option<&str>,
    after: Option<String>,
) -> Result<CommitResult, CoreError> {
    let commit_created = after.as_deref() != before && after.is_some();
    Ok(match status {
        CommitStatus::Committed => CommitResult::Committed {
            head: after.ok_or_else(|| {
                CoreError::from(GitError::CommandFailed {
                    code: None,
                    stderr: "HEAD cannot be read after the commit".into(),
                })
            })?,
        },
        CommitStatus::Failed { code } => CommitResult::Failed { code },
        CommitStatus::Cancelled => CommitResult::Cancelled {
            commit_created,
            head: after,
        },
        CommitStatus::CancelIncomplete => CommitResult::CancelIncomplete {
            commit_created,
            head: after,
        },
        CommitStatus::RewordChangedTree { new_head } => {
            CommitResult::RewordChangedTree { new_head }
        }
    })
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

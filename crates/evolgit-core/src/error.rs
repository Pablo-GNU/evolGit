//! Errors reported by EvolGit's repository services.

use std::{fmt, path::PathBuf, time::Duration};

use crate::{commit_context::IdentityUnset, write_guard::SnapshotDrift};
use evolgit_git::{
    path::GitPath, status::StatusParseError, worktree::WorktreeParseError, GitError, GitVersion,
    PlanError,
};

#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum CoreError {
    InvalidPath {
        reason: String,
    },
    GitMissing {
        program: PathBuf,
    },
    GitTooOld {
        found: GitVersion,
        required: (u32, u32, u32),
    },
    NotARepository,
    /// A bare Linux path (`/home/...`) was given on a Windows host, where it
    /// names no repository; WSL locations are written `\\wsl.localhost\<distro>\...`.
    LinuxPathOnWindows {
        path: String,
    },
    DubiousOwnership,
    PathOutsideRepository,
    BareRepositoryHasNoWorkTree,
    WorktreeMissing {
        path: GitPath,
    },
    GitFailed {
        code: Option<i32>,
        stderr: String,
    },
    Timeout {
        after: Duration,
    },
    OutputTooLarge {
        limit: usize,
    },
    /// Git has no usable `user.name` and/or `user.email` for the repository's environment.
    IdentityUnset {
        missing_name: bool,
        missing_email: bool,
    },
    /// The commit plan is not valid; nothing was run.
    InvalidCommitPlan(PlanError),
    /// HEAD or the staged set is not what the user reviewed; nothing was written.
    StaleSnapshot {
        drift: Box<SnapshotDrift>,
    },
    /// The staging target or patch differs from what was reviewed.
    StaleStageReview,
    /// A target could not be read at review or recheck. Nothing was staged.
    StageUnreadable {
        path: GitPath,
    },
    /// Discard execution is disabled until recovery has been proven.
    DiscardUnavailable,
    /// Git cannot receive the reviewed literal path list for restore or rm.
    DiscardMissingCapability,
    /// Discard no longer matches the reviewed target, scope or bytes.
    StaleDiscardReview,
    /// A commit or index operation already owns this repository's write slot.
    WriteBusy,
    /// The index write succeeded but the following status read failed.
    IndexRefreshFailed(Box<CoreError>),
    /// `index.lock` was still present after the bounded retries; nothing was written.
    IndexLocked {
        lock_path: PathBuf,
    },
    ParseWorktrees(WorktreeParseError),
    ParseStatus(StatusParseError),
}

impl CoreError {
    /// Stable error code for the IPC boundary.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidPath { .. } => "invalid_path",
            Self::GitMissing { .. } => "git_missing",
            Self::GitTooOld { .. } => "git_too_old",
            Self::NotARepository => "not_a_repository",
            Self::LinuxPathOnWindows { .. } => "linux_path_on_windows",
            Self::DubiousOwnership => "dubious_ownership",
            Self::PathOutsideRepository => "path_outside_repository",
            Self::BareRepositoryHasNoWorkTree => "bare_repository_has_no_work_tree",
            Self::WorktreeMissing { .. } => "worktree_missing",
            Self::GitFailed { .. } => "git_failed",
            Self::Timeout { .. } => "timeout",
            Self::OutputTooLarge { .. } => "output_too_large",
            Self::IdentityUnset { .. } => "identity_unset",
            Self::InvalidCommitPlan(_) => "invalid_commit_plan",
            Self::StaleSnapshot { .. } | Self::StaleStageReview | Self::StaleDiscardReview => {
                "stale_snapshot"
            }
            Self::DiscardUnavailable => "discard_unavailable",
            Self::DiscardMissingCapability => "discard_missing_capability",
            Self::StageUnreadable { .. } => "stage_unreadable",
            Self::WriteBusy => "write_busy",
            Self::IndexRefreshFailed(_) => "index_refresh_failed",
            Self::IndexLocked { .. } => "index_locked",
            Self::ParseWorktrees(_) | Self::ParseStatus(_) => "parse_error",
        }
    }
}

impl From<GitError> for CoreError {
    fn from(error: GitError) -> Self {
        match error {
            GitError::GitNotFound { program } | GitError::NotExecutable { program } => {
                Self::GitMissing { program }
            }
            GitError::GitTooOld { found, required } => Self::GitTooOld { found, required },
            GitError::NotARepository { .. } => Self::NotARepository,
            GitError::DubiousOwnership { .. } => Self::DubiousOwnership,
            GitError::Timeout { after } => Self::Timeout { after },
            GitError::OutputTooLarge { limit } => Self::OutputTooLarge { limit },
            GitError::CommandFailed { code, stderr } => Self::GitFailed { code, stderr },
            other => Self::GitFailed {
                code: None,
                stderr: other.to_string(),
            },
        }
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath { reason } => write!(f, "Invalid path: {reason}"),
            Self::GitMissing { program } => {
                write!(f, "Git is missing or not executable: {}", program.display())
            }
            Self::GitTooOld {
                found,
                required: (major, minor, patch),
            } => write!(
                f,
                "Git {major}.{minor}.{patch} or newer is required; found {}",
                found.raw
            ),
            Self::NotARepository => f.write_str("Not a Git repository or worktree"),
            Self::LinuxPathOnWindows { path } => write!(
                f,
                r"The Linux path {path} cannot be opened directly on Windows. Write it as \\wsl.localhost\<distro>{}, with the name of an enabled distribution.",
                path.replace('/', r"\")
            ),
            Self::DubiousOwnership => f.write_str("Git rejected the repository ownership"),
            Self::PathOutsideRepository => f.write_str("Path is not a worktree of this repository"),
            Self::BareRepositoryHasNoWorkTree => f.write_str("A bare repository has no worktree"),
            Self::WorktreeMissing { path } => {
                write!(f, "Worktree directory is unavailable: {path}")
            }
            Self::GitFailed {
                code: Some(code),
                stderr,
            } => {
                write!(f, "Git exited with code {code}: {stderr}")
            }
            Self::GitFailed { code: None, stderr } => write!(f, "Git failed: {stderr}"),
            Self::Timeout { after } => write!(f, "Git timed out after {after:?}"),
            Self::OutputTooLarge { limit } => write!(f, "Git output exceeded {limit} bytes"),
            Self::IdentityUnset {
                missing_name,
                missing_email,
            } => IdentityUnset {
                missing_name: *missing_name,
                missing_email: *missing_email,
            }
            .fmt(f),
            Self::InvalidCommitPlan(error) => error.fmt(f),
            Self::StaleSnapshot { .. } => f.write_str(
                "HEAD or the staged changes changed since you reviewed them; review them again before committing",
            ),
            Self::StaleStageReview => f.write_str(
                "The selected changes no longer match; refresh and review them again before staging or unstaging",
            ),
            Self::DiscardUnavailable => f.write_str(crate::DISCARD_UNAVAILABLE_REASON),
            Self::DiscardMissingCapability => f.write_str(
                "Discard needs Git 2.26 or newer for --pathspec-from-file and --pathspec-file-nul.",
            ),
            Self::StaleDiscardReview => f.write_str(
                "The selected changes no longer match; refresh and review them again before discarding",
            ),
            Self::StageUnreadable { path } => write!(
                f, "Cannot read {path} for staging. Nothing was staged. Check access, then refresh and review again."
            ),
            Self::WriteBusy => f.write_str("Another write of this repository is still running"),
            Self::IndexRefreshFailed(cause) => write!(f, "The index was updated, but its status could not be refreshed: {cause}"),
            Self::IndexLocked { lock_path } => write!(
                f,
                "Another Git process holds the index lock {}. EvolGit does not remove it; wait for that process to finish, then retry",
                lock_path.display()
            ),
            Self::ParseWorktrees(error) => write!(f, "Invalid Git worktree listing: {error:?}"),
            Self::ParseStatus(error) => write!(f, "Invalid Git worktree status: {error:?}"),
        }
    }
}

impl std::error::Error for CoreError {}

#[cfg(test)]
mod tests;

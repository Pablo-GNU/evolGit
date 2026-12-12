use evolgit_core::CoreError;
use serde::Serialize;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct IpcError {
    pub code: String,
    pub message: String,
}

impl IpcError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn unknown_repository() -> Self {
        Self::new("unknown_repository", "Repository is not open")
    }

    /// A commit plan over a limit of the IPC boundary; plans Git's rules refuse
    /// come from `CoreError::InvalidCommitPlan` with the same code.
    pub fn invalid_commit_plan(message: impl Into<String>) -> Self {
        Self::new("invalid_commit_plan", message)
    }

    /// Another commit of this repository is still running.
    pub fn commit_busy() -> Self {
        Self::new(
            "commit_busy",
            "Another commit of this repository is still running",
        )
    }

    /// The repository is on a WSL distribution that is not enabled for EvolGit,
    /// so no agent can commit there; Windows Git is never run on a WSL path instead.
    pub fn wsl_commit_unavailable() -> Self {
        Self::new(
            "wsl_commit_unavailable",
            "Committing in a repository on a WSL distribution that is not enabled for EvolGit is not available; enable the distribution first",
        )
    }

    /// The operation finished, never existed or belongs to another session.
    pub fn unknown_operation() -> Self {
        Self::new("unknown_operation", "No commit with this id is running")
    }

    /// `cancel_clone` named a clone that is not running (finished, or never started).
    pub fn unknown_clone_operation() -> Self {
        Self::new("unknown_operation", "No clone with this id is running")
    }

    /// The snapshot token is unknown, forged, for another repository or
    /// worktree, or replaced by a newer one: review the staged changes again.
    pub fn unknown_snapshot() -> Self {
        Self::new(
            "stale_snapshot",
            "The staged changes were not reviewed in this session or have been replaced; review them again before committing",
        )
    }

    /// The clone's plan is not one Git can run (an unusable URL or folder name);
    /// nothing ran and nothing was written.
    pub fn clone_invalid_plan(message: impl Into<String>) -> Self {
        Self::new("invalid_clone_plan", message)
    }

    /// Another clone into this destination is still running.
    pub fn clone_busy() -> Self {
        Self::new(
            "clone_busy",
            "Another clone into this destination is still running",
        )
    }

    /// Cloning inside a WSL distribution needs that distribution enabled for EvolGit
    /// (`T8`); Windows Git is never run on a WSL path instead.
    pub fn clone_in_distribution_unavailable() -> Self {
        Self::new(
            "clone_in_distribution_unavailable",
            "Cloning inside a WSL distribution needs it enabled for EvolGit; enable the distribution in Settings and try again",
        )
    }

    // Transport codes of the WSL agent client. Stable: the UI keys its messages on them.

    /// The launcher (`wsl.exe`) is missing or WSL is not installed.
    pub fn wsl_unavailable(message: impl Into<String>) -> Self {
        Self::new("wsl_unavailable", message)
    }

    /// `wsl.exe` exists but listing the distributions failed or printed
    /// something unreadable; the message carries what it said.
    pub fn wsl_list_failed(message: impl Into<String>) -> Self {
        Self::new("wsl_list_failed", message)
    }

    pub fn distro_not_found(message: impl Into<String>) -> Self {
        Self::new("distro_not_found", message)
    }

    pub fn agent_not_installed(message: impl Into<String>) -> Self {
        Self::new("agent_not_installed", message)
    }

    /// The agent did not start, died, timed out or sent something malformed.
    pub fn agent_failed(message: impl Into<String>) -> Self {
        Self::new("agent_failed", message)
    }

    pub fn protocol_mismatch(message: impl Into<String>) -> Self {
        Self::new("protocol_mismatch", message)
    }

    /// The result of this request does not fit in one response line. Only this
    /// request fails; the agent session and the other repositories are intact.
    pub fn response_too_large(message: impl Into<String>) -> Self {
        Self::new("response_too_large", message)
    }

    /// The distribution belongs to another tool (Docker Desktop...) and is
    /// never enabled for EvolGit.
    pub fn tool_owned_distribution(message: impl Into<String>) -> Self {
        Self::new("tool_owned_distribution", message)
    }
}

impl From<CoreError> for IpcError {
    fn from(error: CoreError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

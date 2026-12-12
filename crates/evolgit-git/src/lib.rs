//! Git CLI integration for EvolGit.

pub mod clone;
pub mod commit;
pub mod path;
pub mod runner;
pub mod ssh;
pub mod status;
pub mod stream;
pub mod worktree;

pub use clone::{
    CloneError, CloneEvent, CloneFailure, CloneOutcome, ClonePhase, ClonePlan, ClonePlanError,
    CloneRunner, CloneSource, CloneStatus, DestinationAfter, PhaseUpdate, Transport,
};
pub use commit::{
    CoAuthor, CommitError, CommitMode, CommitOutcome, CommitPlan, CommitRunner, CommitStatus,
    PlanError, Signing,
};
pub use runner::{
    GitCapabilities, GitError, GitOutput, GitRunner, GitVersion, RevParseQuery, MIN_GIT_VERSION,
};
pub use ssh::{
    Acceptance, AcceptedKey, HostKeyReport, HostKeyState, SshError, SshHostKeys, SshKey, SshRemote,
    SshTools,
};
pub use stream::{CancelToken, OutputChunk, OutputStream, RetainedOutput};

/// The name of this crate.
pub const CRATE: &str = "evolgit-git";

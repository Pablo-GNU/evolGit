//! Git CLI integration for EvolGit.

pub mod commit;
pub mod path;
pub mod runner;
pub mod status;
pub mod stream;
pub mod worktree;

pub use commit::{
    CoAuthor, CommitError, CommitMode, CommitOutcome, CommitPlan, CommitRunner, CommitStatus,
    PlanError, Signing,
};
pub use runner::{
    GitCapabilities, GitError, GitOutput, GitRunner, GitVersion, RevParseQuery, MIN_GIT_VERSION,
};
pub use stream::{CancelToken, OutputChunk, OutputStream, RetainedOutput};

/// The name of this crate.
pub const CRATE: &str = "evolgit-git";

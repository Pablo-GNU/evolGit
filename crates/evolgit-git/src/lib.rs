//! Git CLI integration for EvolGit.

pub mod path;
pub mod runner;
pub mod status;
pub mod worktree;

pub use runner::{
    GitCapabilities, GitError, GitOutput, GitRunner, GitVersion, RevParseQuery, MIN_GIT_VERSION,
};

/// The name of this crate.
pub const CRATE: &str = "evolgit-git";

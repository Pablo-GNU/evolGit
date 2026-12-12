//! Environments in which EvolGit can access Git repositories.

/// Where Git runs. WSL support arrives in a later slice.
#[non_exhaustive]
pub enum Environment {
    Native,
}

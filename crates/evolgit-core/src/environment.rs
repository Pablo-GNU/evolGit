//! Environments in which EvolGit can access Git repositories.

/// Where Git runs.
#[non_exhaustive]
pub enum Environment {
    Native,
    /// A WSL distribution, reached through its agent.
    Wsl {
        distro: String,
    },
}

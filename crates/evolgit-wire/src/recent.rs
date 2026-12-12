//! The Recent list: the repositories the user opened, most recent first. An
//! entry holds a name, the environment and the path plus when it was last
//! opened, and nothing else: no credential and no repository content.

use serde::{Deserialize, Serialize};

use crate::{dto::PathDto, environments::EnvironmentDto};

/// How many entries the app keeps (`evolgit-app-slice4.md`, Q3 and D13).
pub const MAX_RECENT_REPOSITORIES: usize = 10;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecentRepositoryDto {
    /// The last component of the repository root: what the list shows.
    pub name: String,
    /// Where the repository is served.
    pub environment: EnvironmentDto,
    /// The repository root: with the environment, what makes two entries the
    /// same repository, and what an Open (or a Clone) types again.
    pub path: PathDto,
    /// Milliseconds since the Unix epoch, from the app's clock.
    pub last_opened_at: u64,
}

impl RecentRepositoryDto {
    /// The entry an Open (and, once it opens the repository, a Clone) records.
    pub fn opened(repository: &crate::dto::RepositoryDto, last_opened_at: u64) -> Self {
        Self {
            name: root_name(&repository.root),
            environment: repository.environment.clone(),
            path: repository.root.clone(),
            last_opened_at,
        }
    }

    /// Identity is the environment plus the path, in the path's raw bytes.
    pub fn same_repository(&self, other: &Self) -> bool {
        self.environment == other.environment && self.path.raw == other.path.raw
    }
}

/// The last component of the root, whether it is separated by `/` or `\`; a
/// root with no component keeps its display, never an empty name.
fn root_name(root: &PathDto) -> String {
    let separator = |character: char| character == '/' || character == '\\';
    match root
        .display
        .trim_end_matches(separator)
        .rsplit(separator)
        .next()
    {
        Some(name) if !name.is_empty() => name.into(),
        _ => root.display.clone(),
    }
}

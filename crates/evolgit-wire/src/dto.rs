//! Wire types for the desktop UI, independent of Tauri and Git's raw output.

use evolgit_core::{
    LocationKind, LocationWarning, Repository, RepositoryKind, WorktreeEntry, WorktreeStatus,
};
use evolgit_git::{
    path::GitPath,
    status::{
        BranchHead, BranchInfo, ChangeKind, Conflict, ConflictKind, FileChange, StatusGroups,
    },
    worktree::WorktreeKind,
    GitCapabilities,
};
use serde::{Deserialize, Serialize};

use crate::{base64, environments::EnvironmentDto};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PathDto {
    pub display: String,
    pub raw: String,
}

impl PathDto {
    /// A path this side produced (a destination the user typed, a `known_hosts` the
    /// environment named). A path Git printed keeps its exact bytes: use
    /// [`PathDto::from`] for it.
    pub fn of_path(path: &std::path::Path) -> Self {
        let display = path.to_string_lossy().into_owned();
        Self {
            raw: base64::encode(display.as_bytes()),
            display,
        }
    }
}

impl From<GitPath> for PathDto {
    fn from(path: GitPath) -> Self {
        Self {
            display: path.to_string_lossy().into_owned(),
            raw: base64::encode(path.as_bytes()),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryDto {
    pub id: String,
    pub root: PathDto,
    pub common_dir: PathDto,
    pub kind: String,
    pub is_linked_worktree: bool,
    pub location: LocationDto,
    pub environment: EnvironmentDto,
    pub warnings: Vec<WarningDto>,
    pub git: GitDto,
}

/// Whether `open_repository` registered the repository, or Open only goes to a tab
/// that already has it: one repository is one handle (`D2`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpenOutcomeDto {
    /// This call registered it, and its id is new.
    Opened,
    /// The app already had it open: this call registered nothing, and `repository`
    /// is the tab Open goes to.
    AlreadyOpen,
}

/// The answer of `open_repository`. The repository keeps the shape the UI already
/// reads; `outcome` says whether the call registered it or found its tab (`D2`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenRepositoryDto {
    pub outcome: OpenOutcomeDto,
    #[serde(flatten)]
    pub repository: RepositoryDto,
}

impl From<RepositoryDto> for OpenRepositoryDto {
    fn from(repository: RepositoryDto) -> Self {
        Self {
            outcome: OpenOutcomeDto::Opened,
            repository,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LocationDto {
    Native,
    WslUnc { distro: String },
    WindowsMountedInWsl,
    OtherUnc,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum WarningDto {
    WslUncPath { distro: String },
    SlowWindowsMount,
}

impl From<LocationWarning> for WarningDto {
    fn from(warning: LocationWarning) -> Self {
        match warning {
            LocationWarning::WslUncPath { distro } => Self::WslUncPath { distro },
            LocationWarning::SlowWindowsMount => Self::SlowWindowsMount,
        }
    }
}

/// What a read-only location check found, exactly once: the answer to
/// `check_location`, the check Open runs before it opens anything (`D4`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LocationCheckStateDto {
    /// Open would register this repository.
    Ready,
    /// The app already has this repository open: Open goes to that tab (`D2`).
    AlreadyOpen,
    /// A linked worktree's own folder: Open registers the repository with that worktree selected.
    Worktree,
    /// A folder inside a worktree: Open resolves it to `root`.
    Subfolder,
    /// The folder exists and is not a Git repository or worktree.
    NotARepository,
    /// The folder is not there.
    MissingFolder,
    /// A path of a WSL distribution that is not enabled for EvolGit.
    DistributionNotEnabled,
    /// A Clone destination that already holds the clone of the URL its check carried
    /// (`T14`): the app offers that clone instead of refusing a folder it would never
    /// overwrite. Only an enabled native check answers it; Open's own check carries no
    /// URL and never answers it.
    AlreadyCloned,
}

/// The answer of `check_location`: the state of one environment and path, and
/// what the state needs to be shown and acted on. A check registers nothing, so
/// typing a path never changes what is open (`D4`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocationCheckDto {
    pub state: LocationCheckStateDto,
    /// The environment the path belongs to: the host, or the distribution that serves it.
    pub environment: EnvironmentDto,
    /// The resolved repository root; present exactly for `ready`, `alreadyOpen`,
    /// `worktree`, `subfolder` and `alreadyCloned`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<PathDto>,
    /// The open repository the path is; present exactly for `alreadyOpen`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    /// The owning repository of a native linked worktree; `root` still names the selected checkout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_repository_root: Option<PathDto>,
    /// A native Clone preview found an occupied destination that is not a repository.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination_not_empty: Option<bool>,
    /// Notes that do not change the state, such as the slow `/mnt/c` path; absent when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<WarningDto>,
}

impl LocationCheckDto {
    /// The path is a repository Open can register.
    pub fn found(
        state: LocationCheckStateDto,
        environment: EnvironmentDto,
        root: PathDto,
        warnings: Vec<WarningDto>,
    ) -> Self {
        Self {
            state,
            environment,
            root: Some(root),
            repository_id: None,
            worktree_repository_root: None,
            destination_not_empty: None,
            warnings,
        }
    }

    /// Open goes to the tab that already has this repository.
    pub fn already_open(
        environment: EnvironmentDto,
        repository_id: String,
        root: PathDto,
        warnings: Vec<WarningDto>,
    ) -> Self {
        Self {
            state: LocationCheckStateDto::AlreadyOpen,
            environment,
            root: Some(root),
            repository_id: Some(repository_id),
            worktree_repository_root: None,
            destination_not_empty: None,
            warnings,
        }
    }

    /// The destination already holds the clone the checked URL names (`T14`).
    pub fn already_cloned(
        environment: EnvironmentDto,
        root: PathDto,
        warnings: Vec<WarningDto>,
    ) -> Self {
        Self {
            state: LocationCheckStateDto::AlreadyCloned,
            environment,
            root: Some(root),
            repository_id: None,
            worktree_repository_root: None,
            destination_not_empty: None,
            warnings,
        }
    }

    /// The path has no repository, or its distribution is not enabled. The
    /// notes of the location come anyway: a `/mnt/c` path is slow whether or not
    /// it holds a repository.
    pub fn without_repository(
        state: LocationCheckStateDto,
        environment: EnvironmentDto,
        warnings: Vec<WarningDto>,
    ) -> Self {
        Self {
            state,
            environment,
            root: None,
            repository_id: None,
            worktree_repository_root: None,
            destination_not_empty: None,
            warnings,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDto {
    pub version: String,
    pub supports_path_format_absolute: bool,
    pub supports_worktree_list_z: bool,
}

impl From<GitCapabilities> for GitDto {
    fn from(git: GitCapabilities) -> Self {
        Self {
            version: git.version.raw,
            supports_path_format_absolute: git.supports_path_format_absolute,
            supports_worktree_list_z: git.supports_worktree_list_z,
        }
    }
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeDto {
    pub path: PathDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub kind: String,
    pub detached: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<ReasonDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prunable: Option<ReasonDto>,
    pub exists_on_disk: bool,
    pub is_selected_root: bool,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReasonDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WorktreeStatusDto {
    pub branch: BranchDto,
    pub groups: GroupsDto,
    pub worktree: WorktreeDto,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oid: Option<String>,
    pub head: BranchHeadDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ahead_behind: Option<AheadBehindDto>,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BranchHeadDto {
    Named { name: String },
    Detached,
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AheadBehindDto {
    pub ahead: u32,
    pub behind: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GroupsDto {
    pub staged: Vec<FileChangeDto>,
    pub unstaged: Vec<FileChangeDto>,
    pub untracked: Vec<PathDto>,
    pub conflicted: Vec<ConflictDto>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeDto {
    pub path: PathDto,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_path: Option<PathDto>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ConflictDto {
    pub path: PathDto,
    pub kind: String,
}

impl RepositoryDto {
    pub fn from_repository(id: String, repository: Repository) -> Self {
        let location = match repository.location {
            LocationKind::Native => LocationDto::Native,
            LocationKind::WslUnc { distro } => LocationDto::WslUnc { distro },
            LocationKind::WindowsMountedInWsl => LocationDto::WindowsMountedInWsl,
            LocationKind::OtherUnc => LocationDto::OtherUnc,
        };
        let warnings = repository
            .warnings
            .into_iter()
            .map(WarningDto::from)
            .collect();
        Self {
            id,
            root: repository.root.into(),
            common_dir: repository.common_dir.into(),
            kind: match repository.kind {
                RepositoryKind::Normal => "normal",
                RepositoryKind::Bare => "bare",
            }
            .into(),
            is_linked_worktree: repository.is_linked_worktree,
            location,
            environment: EnvironmentDto::Native,
            warnings,
            git: repository.git.into(),
        }
    }
}

impl From<WorktreeEntry> for WorktreeDto {
    fn from(entry: WorktreeEntry) -> Self {
        let worktree = entry.worktree;
        Self {
            path: worktree.path.into(),
            head: worktree.head,
            branch: worktree.branch,
            kind: match worktree.kind {
                WorktreeKind::Main => "main",
                WorktreeKind::Linked => "linked",
                WorktreeKind::Bare => "bare",
            }
            .into(),
            detached: worktree.detached,
            locked: worktree.locked.map(|note| ReasonDto {
                reason: note.reason,
            }),
            prunable: worktree.prunable.map(|note| ReasonDto {
                reason: note.reason,
            }),
            exists_on_disk: entry.exists_on_disk,
            is_selected_root: entry.is_selected_root,
        }
    }
}

impl From<WorktreeStatus> for WorktreeStatusDto {
    fn from(status: WorktreeStatus) -> Self {
        Self {
            branch: status.branch.into(),
            groups: status.groups.into(),
            worktree: status.entry.into(),
        }
    }
}

impl From<BranchInfo> for BranchDto {
    fn from(branch: BranchInfo) -> Self {
        Self {
            oid: branch.oid,
            head: branch.head.into(),
            upstream: branch.upstream,
            ahead_behind: branch.ahead_behind.map(|counts| AheadBehindDto {
                ahead: counts.ahead,
                behind: counts.behind,
            }),
        }
    }
}

impl From<BranchHead> for BranchHeadDto {
    fn from(head: BranchHead) -> Self {
        match head {
            BranchHead::Named(name) => Self::Named { name },
            BranchHead::Detached => Self::Detached,
            BranchHead::Unknown => Self::Unknown,
        }
    }
}

impl From<StatusGroups> for GroupsDto {
    fn from(groups: StatusGroups) -> Self {
        Self {
            staged: groups.staged.into_iter().map(FileChangeDto::from).collect(),
            unstaged: groups
                .unstaged
                .into_iter()
                .map(FileChangeDto::from)
                .collect(),
            untracked: groups.untracked.into_iter().map(PathDto::from).collect(),
            conflicted: groups
                .conflicted
                .into_iter()
                .map(ConflictDto::from)
                .collect(),
        }
    }
}

impl From<FileChange> for FileChangeDto {
    fn from(change: FileChange) -> Self {
        Self {
            path: change.path.into(),
            kind: match change.kind {
                ChangeKind::Unmodified => "unmodified",
                ChangeKind::Modified => "modified",
                ChangeKind::TypeChanged => "typeChanged",
                ChangeKind::Added => "added",
                ChangeKind::Deleted => "deleted",
                ChangeKind::Renamed => "renamed",
                ChangeKind::Copied => "copied",
                ChangeKind::UpdatedUnmerged => "updatedUnmerged",
            }
            .into(),
            original_path: change.original_path.map(PathDto::from),
        }
    }
}

impl From<Conflict> for ConflictDto {
    fn from(conflict: Conflict) -> Self {
        Self {
            path: conflict.path.into(),
            kind: match conflict.kind {
                ConflictKind::BothDeleted => "bothDeleted",
                ConflictKind::AddedByUs => "addedByUs",
                ConflictKind::DeletedByThem => "deletedByThem",
                ConflictKind::AddedByThem => "addedByThem",
                ConflictKind::DeletedByUs => "deletedByUs",
                ConflictKind::BothAdded => "bothAdded",
                ConflictKind::BothModified => "bothModified",
            }
            .into(),
        }
    }
}

/// What is at a path, from the environment that can see it: the read probe the
/// WSL route needs to tell a file from a folder that is not there, as the native
/// location check already does (R3-002). Read-only: it looks at the path and
/// writes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PathStateDto {
    Directory,
    File,
    Missing,
}

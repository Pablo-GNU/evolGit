//! Status details in the selected worktree. Status polling stays lightweight.

use std::{
    fs::{self, File},
    hash::{BuildHasher, RandomState},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::LazyLock,
};

use evolgit_git::{
    path::GitPath,
    runner::diff::{PatchPaths, PatchSide, MAX_DIFF_BYTES},
    status::{ChangeKind, StatusGroups},
};

pub use evolgit_git::runner::diff::{DiffContent, DiffUnavailable, PatchHunk};

use super::{native_git_path, Repository, RepositoryService};
use crate::{CoreError, WriteSnapshot};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DiffSide {
    Staged,
    Unstaged,
    Untracked,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorktreeDiff {
    pub side: DiffSide,
    pub path: GitPath,
    /// Only present when this side of status is itself a rename or copy.
    pub original_path: Option<GitPath>,
    pub content: DiffContent,
    /// A compact exact-patch review for this worktree, path and side, valid in
    /// this process. Absent when a hunk would also change a path or mode or is
    /// not available.
    pub hunk_review: Option<String>,
}

impl RepositoryService {
    /// Reads the content behind one path and side of status. Both paths use
    /// Git's raw bytes. A fresh status verifies the requested path and side;
    /// the worktree and index can still change after that check.
    pub fn worktree_diff(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
        side: DiffSide,
        path: &GitPath,
    ) -> Result<WorktreeDiff, CoreError> {
        self.reviewed_worktree_diff(repo, worktree_path, side, path, None)
    }

    /// Lazy expansion must not display newer bytes under an older staging
    /// token: the file could return to its original contents before Stage.
    pub fn reviewed_worktree_diff(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
        side: DiffSide,
        path: &GitPath,
        snapshot: Option<&WriteSnapshot>,
    ) -> Result<WorktreeDiff, CoreError> {
        let (report, entry) = self.read_status(repo, worktree_path)?;
        let worktree = &entry.worktree.path;
        let groups = report.groups();
        if let Some(snapshot) = snapshot {
            if !snapshot.matches_target(&repo.common_dir, worktree)
                || snapshot
                    .drift(&WriteSnapshot::from_status(&report))
                    .is_some()
                || (side != DiffSide::Staged
                    && !snapshot.working_changes_match(&groups, Some(path)))
            {
                return Err(CoreError::StaleStageReview);
            }
        }
        let diff = self.diff_from_status(worktree, &groups, side, path);
        if let Some(snapshot) = snapshot.filter(|_| side != DiffSide::Staged) {
            if snapshot
                .changed_stage_path(
                    self,
                    &native_git_path(worktree)?,
                    Some(path),
                    None,
                    diff.is_ok(),
                )?
                .is_some()
            {
                return Err(CoreError::StaleStageReview);
            }
        }
        diff
    }

    pub(super) fn diff_from_status(
        &self,
        worktree: &GitPath,
        groups: &StatusGroups,
        side: DiffSide,
        path: &GitPath,
    ) -> Result<WorktreeDiff, CoreError> {
        let dir = native_git_path(worktree)?;
        let relative = relative_path(path)?;
        let (original_path, content) = match side {
            DiffSide::Untracked => {
                if !groups.untracked.contains(path) {
                    return Err(not_a_change());
                }
                (None, read_untracked(&dir, &relative))
            }
            DiffSide::Staged | DiffSide::Unstaged => {
                let (changes, patch_side) = if side == DiffSide::Staged {
                    (&groups.staged, PatchSide::Staged)
                } else {
                    (&groups.unstaged, PatchSide::Unstaged)
                };
                let change = changes
                    .iter()
                    .find(|change| &change.path == path)
                    .ok_or_else(not_a_change)?;
                let original_path = match change.kind {
                    ChangeKind::Renamed | ChangeKind::Copied => change.original_path.clone(),
                    _ => None,
                };
                let original = original_path.as_ref().map(relative_path).transpose()?;
                let paths = match (&original, change.kind) {
                    (Some(original), ChangeKind::Renamed) => PatchPaths::Rename {
                        original,
                        path: &relative,
                    },
                    (Some(original), ChangeKind::Copied) => PatchPaths::Copy {
                        original,
                        path: &relative,
                    },
                    _ => PatchPaths::Single(&relative),
                };
                (
                    original_path,
                    self.runner.file_patch(&dir, patch_side, paths)?,
                )
            }
        };
        let hunk_review = match &content {
            DiffContent::Patch { header, hunks }
                if original_path.is_none() && !hunks.is_empty() && regular_file_patch(header) =>
            {
                // Domain and NUL separators make the key specific to this
                // worktree, side and path, not just identical visible text.
                let mut input = b"evolgit-hunk-review\0".to_vec();
                input.extend_from_slice(worktree.as_bytes());
                input.push(0);
                input.extend_from_slice(match side {
                    DiffSide::Staged => b"staged\0",
                    DiffSide::Unstaged => b"unstaged\0",
                    DiffSide::Untracked => unreachable!("untracked content is not a patch"),
                });
                input.extend_from_slice(path.as_bytes());
                input.push(0);
                input.extend_from_slice(header.as_bytes());
                for hunk in hunks {
                    input.extend_from_slice(hunk.text.as_bytes());
                }
                // Reviews are only usable alongside a snapshot in the same
                // process. Use a keyed, 128-bit fingerprint of the exact input,
                // without relying on a subprocess or the repo's object format.
                static HASHER: LazyLock<RandomState> = LazyLock::new(RandomState::new);
                let first = HASHER.hash_one((0u8, input.as_slice()));
                let second = HASHER.hash_one((1u8, input.as_slice()));
                Some(format!("{first:016x}{second:016x}"))
            }
            _ => None,
        };
        Ok(WorktreeDiff {
            side,
            path: path.clone(),
            original_path,
            content,
            hunk_review,
        })
    }
}

// Git applies the header too. Allow ordinary file hunks and whole-file add
// or delete patches, but not a simultaneous chmod or non-regular file mode.
fn regular_file_patch(header: &str) -> bool {
    header.lines().all(|line| {
        if line.starts_with("old mode ") || line.starts_with("new mode ") {
            return false;
        }
        if let Some(mode) = line
            .strip_prefix("new file mode ")
            .or_else(|| line.strip_prefix("deleted file mode "))
            .or_else(|| {
                line.strip_prefix("index ")
                    .and_then(|index| index.split_once(' ').map(|(_, mode)| mode))
            })
        {
            return matches!(mode, "100644" | "100755");
        }
        true
    })
}

pub(super) fn not_a_change() -> CoreError {
    CoreError::InvalidPath {
        reason: "Path is not a change on the requested side of this worktree".into(),
    }
}

pub(super) fn relative_path(path: &GitPath) -> Result<PathBuf, CoreError> {
    let relative = path.to_path_buf().map_err(|_| not_a_change())?;
    if relative.as_os_str().is_empty()
        || path.as_bytes().contains(&0)
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(not_a_change());
    }
    Ok(relative)
}

fn read_untracked(dir: &Path, relative: &Path) -> DiffContent {
    match untracked_bytes(dir, relative) {
        Ok(bytes) => DiffContent::from_untracked(bytes),
        Err(reason) => reason.into(),
    }
}

fn untracked_bytes(dir: &Path, relative: &Path) -> Result<Vec<u8>, DiffUnavailable> {
    use DiffUnavailable::{TooLarge, Unreadable, Unsupported};

    let root = fs::canonicalize(dir).map_err(|_| Unreadable)?;
    let path = root.join(relative);
    let metadata = fs::symlink_metadata(&path).map_err(|_| Unreadable)?;
    // Status can list a symlink or an embedded repository. Neither is an
    // untracked regular file; do not follow links (including directory links).
    if !metadata.is_file() || fs::canonicalize(&path).map_err(|_| Unreadable)? != path {
        return Err(Unsupported);
    }
    if metadata.len() > MAX_DIFF_BYTES as u64 {
        return Err(TooLarge);
    }

    let file = File::open(&path).map_err(|_| Unreadable)?;
    let opened = file.metadata().map_err(|_| Unreadable)?;
    if !opened.is_file() || fs::canonicalize(&path).map_err(|_| Unreadable)? != path {
        return Err(Unsupported);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Don't read a different file if the path changed while opening it.
        if (opened.dev(), opened.ino()) != (metadata.dev(), metadata.ino()) {
            return Err(Unreadable);
        }
    }

    let mut bytes = Vec::new();
    file.take(MAX_DIFF_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Unreadable)?;
    Ok(bytes)
}

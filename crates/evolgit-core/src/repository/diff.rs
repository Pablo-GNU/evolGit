//! Status details in the selected worktree. Status polling stays lightweight.

use std::{
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
};

use evolgit_git::{
    path::GitPath,
    runner::diff::{PatchPaths, PatchSide, MAX_DIFF_BYTES},
    status::ChangeKind,
};

pub use evolgit_git::runner::diff::{DiffContent, DiffUnavailable, PatchHunk};

use super::{native_git_path, Repository, RepositoryService};
use crate::CoreError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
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
        let (report, entry) = self.read_status(repo, worktree_path)?;
        let dir = native_git_path(&entry.worktree.path)?;
        let groups = report.groups();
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
        Ok(WorktreeDiff {
            side,
            path: path.clone(),
            original_path,
            content,
        })
    }
}

fn not_a_change() -> CoreError {
    CoreError::InvalidPath {
        reason: "Path is not a change on the requested side of this worktree".into(),
    }
}

fn relative_path(path: &GitPath) -> Result<PathBuf, CoreError> {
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

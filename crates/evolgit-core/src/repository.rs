//! Opens repositories and inspects worktrees without writing to Git metadata.
//!
//! All Git operations go through the read-only runner. Status always checks a
//! fresh worktree listing before passing a worktree path to Git.

use std::{
    fs,
    path::{Path, PathBuf},
};

use evolgit_git::{
    path::GitPath,
    status::{parse_status, BranchInfo, StatusGroups},
    worktree::{parse_worktree_list, Worktree, WorktreeKind},
    GitCapabilities, GitRunner, RevParseQuery,
};

use crate::{
    classify_location, parse_input_path, warnings, CoreError, Environment, LocationKind,
    LocationWarning,
};

pub struct RepositoryService {
    runner: GitRunner,
    environment: Environment,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Repository {
    pub root: GitPath,
    pub common_dir: GitPath,
    pub kind: RepositoryKind,
    pub is_linked_worktree: bool,
    pub location: LocationKind,
    pub warnings: Vec<LocationWarning>,
    pub git: GitCapabilities,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RepositoryKind {
    Normal,
    Bare,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorktreeEntry {
    pub worktree: Worktree,
    pub exists_on_disk: bool,
    pub is_selected_root: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorktreeStatus {
    pub branch: BranchInfo,
    pub groups: StatusGroups,
    pub unknown_headers: Vec<String>,
    pub entry: WorktreeEntry,
}

impl Default for RepositoryService {
    fn default() -> Self {
        Self::new()
    }
}

impl RepositoryService {
    pub fn new() -> Self {
        Self::with_runner(GitRunner::new())
    }

    pub fn with_runner(runner: GitRunner) -> Self {
        Self {
            runner,
            environment: Environment::Native,
        }
    }

    /// Opens an existing bare repository or the worktree containing the path.
    pub fn open_repository(&self, raw_path: &str) -> Result<Repository, CoreError> {
        let input = parse_input_path(raw_path)?;
        let dir = Path::new(input.as_str());
        if !dir.is_absolute() {
            return Err(CoreError::InvalidPath {
                reason: "path is not absolute in the native environment".into(),
            });
        }
        let metadata = fs::metadata(dir).map_err(|error| CoreError::InvalidPath {
            reason: format!("{}: {error}", dir.display()),
        })?;
        if !metadata.is_dir() {
            return Err(CoreError::InvalidPath {
                reason: format!("{} is not a directory", dir.display()),
            });
        }

        let git = match self.environment {
            Environment::Native => self.runner.probe()?,
        };
        let bare = self.rev_parse_bool(dir, RevParseQuery::IsBareRepository)?;
        let inside_worktree = self.rev_parse_bool(dir, RevParseQuery::IsInsideWorkTree)?;
        let (kind, toplevel) = if bare {
            (RepositoryKind::Bare, None)
        } else if inside_worktree {
            (
                RepositoryKind::Normal,
                Some(self.rev_parse_path(dir, RevParseQuery::ShowToplevel)?),
            )
        } else {
            return Err(CoreError::NotARepository);
        };
        let common_dir = self.rev_parse_path(dir, RevParseQuery::GitCommonDir)?;
        let is_linked_worktree = toplevel.as_ref().is_some_and(|root| {
            let mut main_git_dir = root.as_bytes().to_vec();
            if !main_git_dir.ends_with(b"/") {
                main_git_dir.push(b'/');
            }
            main_git_dir.extend_from_slice(b".git");
            common_dir.as_bytes() != main_git_dir
        });
        let location = classify_location(input.as_str());
        Ok(Repository {
            root: toplevel.unwrap_or_else(|| common_dir.clone()),
            common_dir,
            kind,
            is_linked_worktree,
            warnings: warnings(location.clone()),
            location,
            git,
        })
    }

    fn rev_parse_bool(&self, dir: &Path, query: RevParseQuery) -> Result<bool, CoreError> {
        let output = self.runner.rev_parse(dir, query)?;
        match without_line_ending(&output.stdout) {
            b"true" => Ok(true),
            b"false" => Ok(false),
            value => Err(CoreError::GitFailed {
                code: None,
                stderr: format!("Unexpected Git response to {query:?}: {value:?}"),
            }),
        }
    }

    fn rev_parse_path(&self, dir: &Path, query: RevParseQuery) -> Result<GitPath, CoreError> {
        let output = self.runner.rev_parse(dir, query)?;
        let path = normalize_git_path(without_line_ending(&output.stdout));
        native_git_path(&path)?;
        Ok(path)
    }

    /// Lists Git's worktree records and checks whether each directory exists.
    pub fn list_worktrees(&self, repo: &Repository) -> Result<Vec<WorktreeEntry>, CoreError> {
        let output = self.runner.worktree_list(native_git_path(&repo.root)?)?;
        let worktrees = parse_worktree_list(&output.stdout).map_err(CoreError::ParseWorktrees)?;
        Ok(worktrees
            .into_iter()
            .map(|mut worktree| {
                worktree.path = normalize_git_path(worktree.path.as_bytes());
                // A directory only counts if it still belongs to this repository.
                let exists_on_disk = native_git_path(&worktree.path).is_ok_and(|path| {
                    fs::metadata(&path).is_ok_and(|metadata| metadata.is_dir())
                        && self.shares_common_dir(repo, &path)
                });
                WorktreeEntry {
                    is_selected_root: worktree.path == repo.root,
                    exists_on_disk,
                    worktree,
                }
            })
            .collect())
    }

    fn shares_common_dir(&self, repo: &Repository, dir: &Path) -> bool {
        let Ok(output) = self.runner.rev_parse(dir, RevParseQuery::GitCommonDir) else {
            return false;
        };
        let found = normalize_git_path(without_line_ending(&output.stdout));
        let canonical = |path: &GitPath| {
            path.to_path_buf()
                .ok()
                .and_then(|p| fs::canonicalize(p).ok())
        };
        match (canonical(&found), canonical(&repo.common_dir)) {
            (Some(found), Some(expected)) => found == expected,
            _ => found == repo.common_dir,
        }
    }

    /// Reads status only for an available, non-bare worktree in the current listing.
    pub fn worktree_status(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
    ) -> Result<WorktreeStatus, CoreError> {
        let requested = normalize_git_path(worktree_path.as_bytes());
        let entry = self
            .list_worktrees(repo)?
            .into_iter()
            .find(|entry| entry.worktree.path == requested)
            .ok_or(CoreError::PathOutsideRepository)?;
        if entry.worktree.kind == WorktreeKind::Bare {
            return Err(CoreError::BareRepositoryHasNoWorkTree);
        }
        if !entry.exists_on_disk {
            return Err(CoreError::WorktreeMissing {
                path: entry.worktree.path,
            });
        }

        let output = self.runner.status(native_git_path(&entry.worktree.path)?)?;
        let report = parse_status(&output.stdout).map_err(CoreError::ParseStatus)?;
        Ok(WorktreeStatus {
            groups: report.groups(),
            branch: report.branch,
            unknown_headers: report.unknown_headers,
            entry,
        })
    }
}

fn native_git_path(path: &GitPath) -> Result<PathBuf, CoreError> {
    let native = path.to_path_buf().map_err(|error| CoreError::InvalidPath {
        reason: error.to_string(),
    })?;
    if !native.is_absolute() || path.as_bytes().contains(&0) {
        return Err(CoreError::InvalidPath {
            reason: "Git returned a path that is not a valid native absolute path".into(),
        });
    }
    Ok(native)
}

// Strip only the Git line terminator, not spaces or newlines in filenames.
fn without_line_ending(bytes: &[u8]) -> &[u8] {
    let line = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    if cfg!(windows) {
        return line.strip_suffix(b"\r").unwrap_or(line);
    }
    line
}

// Keep byte identity on Unix; on Windows, use Git's forward slash spelling.
// Never resolve symlinks or collapse dot components in a supplied status path.
fn normalize_git_path(bytes: &[u8]) -> GitPath {
    let mut bytes = bytes.to_vec();
    if cfg!(windows) {
        for byte in &mut bytes {
            if *byte == b'\\' {
                *byte = b'/';
            }
        }
        if let Some(drive @ [b'a'..=b'z' | b'A'..=b'Z', b':', b'/', ..]) =
            bytes.strip_prefix(b"//?/")
        {
            return GitPath::from(drive.to_vec());
        }
    }
    GitPath::from(bytes)
}

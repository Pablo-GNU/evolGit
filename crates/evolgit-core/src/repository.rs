//! Repository inspection and guarded writes in the selected worktree.
//!
//! Resolve the target against a fresh worktree listing before passing it to Git.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use evolgit_git::{
    path::GitPath,
    status::{parse_status, BranchInfo, StatusGroups, StatusReport},
    worktree::{parse_worktree_list, Worktree, WorktreeKind},
    CommitRunner, GitCapabilities, GitError, GitRunner, RevParseQuery,
};

use crate::{
    classify_location,
    commit_context::{AuthorIdentity, CommitContext, IdentityUnset, StagedSummary},
    parse_input_path, warnings,
    write_guard::{ActiveWrite, WriteSnapshot},
    CoreError, Environment, LocationKind, LocationWarning,
};

mod commit_write;
mod diff;
mod discard;
#[cfg(test)]
#[path = "../tests/discard_probe.rs"]
mod discard_probes;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod discard_test_support;
#[cfg(test)]
#[path = "../tests/discard.rs"]
mod discard_tests;
mod stage;

pub use commit_write::{CommitEvent, CommitPreview, CommitReport, CommitResult};
pub use diff::{DiffContent, DiffSide, DiffUnavailable, PatchHunk, WorktreeDiff};
pub use discard::{
    DiscardAction, DiscardEffect, DiscardFailure, DiscardPreview, DiscardRequest, DiscardResult,
    DiscardScope, DiscardStep, DISCARD_UNAVAILABLE_REASON,
};
pub(crate) use stage::StageIdentity;
pub use stage::{StageDirection, StageEvent, StageScope};

/// Repository inspection and guarded writes in the selected environment.
///
/// A production caller cannot opt into the test-only Discard engine:
/// ```compile_fail
/// evolgit_core::RepositoryService::new().with_discard_enabled_for_tests();
/// ```
pub struct RepositoryService {
    runner: GitRunner,
    /// Runs the same Git program as `runner`.
    commit_runner: CommitRunner,
    environment: Environment,
    #[cfg(test)]
    discard_enabled: bool,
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

/// What a typed path is for Open, without opening it (`D4`): the answer of
/// [`RepositoryService::check_location`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocationCheck {
    /// The path is a repository's own folder.
    Repository(Repository),
    /// The path is a folder inside the worktree of this repository.
    Subfolder(Repository),
    /// The folder exists and is not a Git repository or worktree.
    NotARepository,
    /// The folder is not there.
    Missing,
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

impl WorktreeStatus {
    fn from_report(report: StatusReport, entry: WorktreeEntry) -> Self {
        Self {
            groups: report.groups(),
            branch: report.branch,
            unknown_headers: report.unknown_headers,
            entry,
        }
    }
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
            commit_runner: CommitRunner::new().with_program(runner.program().to_path_buf()),
            runner,
            environment: Environment::Native,
            #[cfg(test)]
            discard_enabled: false,
        }
    }

    /// Exercises the destructive engine in disposable repositories. This is
    /// not recovery proof; production constructors must leave the gate closed
    /// until a verified recovery implementation exists (slice 5 D7).
    #[cfg(test)]
    fn with_discard_enabled_for_tests(mut self) -> Self {
        self.discard_enabled = true;
        self
    }

    /// What the Git this service runs supports, without opening a repository.
    pub fn git_capabilities(&self) -> Result<GitCapabilities, CoreError> {
        Ok(self.runner.probe()?)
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
            Environment::Wsl { .. } => {
                return Err(CoreError::InvalidPath {
                    reason: "WSL environments are not served by the native service".into(),
                })
            }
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
        // A primary checkout's git dir is the common dir, wherever it lives.
        let git_dir = self.rev_parse_path(dir, RevParseQuery::GitDir)?;
        let is_linked_worktree = !same_dir(&git_dir, &common_dir);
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

    /// Answers what Open would do with `raw_path` without opening it: the same
    /// probes as [`Self::open_repository`] (which resolves a subfolder or a
    /// linked worktree folder to its toplevel), plus whether the folder is the
    /// repository's own root or one below it. Registers nothing and writes
    /// nothing (`D4`); Git's own failures (a missing Git, an untrusted
    /// repository...) stay errors instead of becoming a state.
    pub fn check_location(&self, raw_path: &str) -> Result<LocationCheck, CoreError> {
        let input = parse_input_path(raw_path)?;
        let dir = Path::new(input.as_str());
        if !dir.is_absolute() {
            return Err(CoreError::InvalidPath {
                reason: "path is not absolute in the native environment".into(),
            });
        }
        match fs::metadata(dir) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Ok(LocationCheck::NotARepository),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(LocationCheck::Missing)
            }
            Err(error) => {
                return Err(CoreError::InvalidPath {
                    reason: format!("{}: {error}", dir.display()),
                })
            }
        }
        let repository = match self.open_repository(input.as_str()) {
            Ok(repository) => repository,
            Err(CoreError::NotARepository) => return Ok(LocationCheck::NotARepository),
            Err(error) => return Err(error),
        };
        // Both sides exist, so canonicalizing settles a trailing separator, a
        // `.`/`..` component and a symlink to the repository's own folder.
        let root = fs::canonicalize(dir).ok();
        Ok(if root.is_some() && root == canonical(&repository.root) {
            LocationCheck::Repository(repository)
        } else {
            LocationCheck::Subfolder(repository)
        })
    }

    /// Whether the repository's `origin` remote is the clone `url` names, read-only
    /// (`D4`, `T14`).
    ///
    /// The URLs are compared exactly as written after trimming surrounding
    /// whitespace, every trailing `/` and one trailing `.git`. So
    /// `https://host/owner/repo`, `https://host/owner/repo/` and
    /// `https://host/owner/repo.git` are the same clone, while nothing else is
    /// normalised: an scp-like `git@host:owner/repo` and the `ssh://host/owner/repo`
    /// spelling of it do not match, nor do the `https://` and `ssh://` forms of one
    /// repository, nor two names that differ in case. A repository without an
    /// `origin` remote names no clone.
    pub fn is_clone_of(&self, repository: &Repository, url: &str) -> Result<bool, CoreError> {
        Ok(self
            .origin_remote(repository)?
            .is_some_and(|origin| same_clone_url(&origin, url)))
    }

    /// The URL of the repository's `origin` remote: one read-only Git call, or `None`
    /// when it names none.
    fn origin_remote(&self, repository: &Repository) -> Result<Option<String>, CoreError> {
        let dir = native_git_path(&repository.root)?;
        match self.runner.remote_origin_url(dir) {
            Ok(output) => {
                let url = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                Ok((!url.is_empty()).then_some(url))
            }
            // `git config --get` exits 1, with no output, when the key is unset.
            Err(GitError::CommandFailed { code: Some(1), .. }) => Ok(None),
            Err(error) => Err(error.into()),
        }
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

    fn read_worktrees(&self, repo: &Repository) -> Result<Vec<Worktree>, CoreError> {
        let output = self.runner.worktree_list(native_git_path(&repo.root)?)?;
        parse_worktree_list(&output.stdout).map_err(CoreError::ParseWorktrees)
    }

    /// The owning repository's primary checkout (or bare directory). Git lists
    /// it first, even when the path we opened is a linked worktree.
    pub fn primary_worktree_path(&self, repo: &Repository) -> Result<Option<GitPath>, CoreError> {
        Ok(self
            .read_worktrees(repo)?
            .first()
            .map(|worktree| normalize_git_path(worktree.path.as_bytes())))
    }

    /// Lists Git's worktree records and checks whether each directory exists.
    pub fn list_worktrees(&self, repo: &Repository) -> Result<Vec<WorktreeEntry>, CoreError> {
        Ok(self
            .read_worktrees(repo)?
            .into_iter()
            .map(|mut worktree| {
                worktree.path = normalize_git_path(worktree.path.as_bytes());
                // A directory only counts if it is this registered worktree.
                let exists_on_disk = native_git_path(&worktree.path).is_ok_and(|path| {
                    fs::metadata(&path).is_ok_and(|metadata| metadata.is_dir())
                        && self.is_registered_checkout(repo, &worktree, &path)
                });
                WorktreeEntry {
                    is_selected_root: worktree.path == repo.root,
                    exists_on_disk,
                    worktree,
                }
            })
            .collect())
    }

    /// Checks that `dir` is the checkout Git registered at the listed path,
    /// not another worktree or repository reached through a symlink.
    fn is_registered_checkout(&self, repo: &Repository, worktree: &Worktree, dir: &Path) -> bool {
        let Ok(git_dir) = self.rev_parse_path(dir, RevParseQuery::GitDir) else {
            return false;
        };
        if worktree.kind != WorktreeKind::Linked {
            return same_dir(&git_dir, &repo.common_dir);
        }
        let linked_git_dir = canonical(&git_dir);
        let registry = canonical(&repo.common_dir).and_then(|common| {
            let registry = common.join("worktrees");
            fs::canonicalize(registry).ok()
        });
        let (Some(linked_git_dir), Some(registry)) = (linked_git_dir, registry) else {
            return false;
        };
        if linked_git_dir.parent() != Some(registry.as_path()) {
            return false;
        }
        // Git records the worktree's `.git` file path here.
        let Ok(recorded) = fs::read(linked_git_dir.join("gitdir")) else {
            return false;
        };
        let recorded = normalize_git_path(without_line_ending(&recorded));
        let mut expected = trim_trailing_slashes(worktree.path.as_bytes()).to_vec();
        expected.extend_from_slice(b"/.git");
        trim_trailing_slashes(recorded.as_bytes()) == expected
    }

    /// Reads status only for an available, non-bare worktree in the current listing.
    pub fn worktree_status(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
    ) -> Result<WorktreeStatus, CoreError> {
        let (report, entry) = self.read_status(repo, worktree_path)?;
        Ok(WorktreeStatus::from_report(report, entry))
    }

    /// The listed, available, non-bare worktree at `worktree_path`.
    fn resolve_worktree(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
    ) -> Result<WorktreeEntry, CoreError> {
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
        Ok(entry)
    }

    fn read_status(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
    ) -> Result<(StatusReport, WorktreeEntry), CoreError> {
        let entry = self.resolve_worktree(repo, worktree_path)?;
        let report = self.status_report(&native_git_path(&entry.worktree.path)?)?;
        Ok((report, entry))
    }

    fn status_report(&self, dir: &Path) -> Result<StatusReport, CoreError> {
        let output = self.runner.status(dir)?;
        parse_status(&output.stdout).map_err(CoreError::ParseStatus)
    }

    fn index_lock_path(&self, dir: &Path) -> Result<PathBuf, CoreError> {
        let git_dir = self.rev_parse_path(dir, RevParseQuery::GitDir)?;
        Ok(native_git_path(&git_dir)?.join("index.lock"))
    }

    fn begin_write(&self, repo: &Repository) -> Result<ActiveWrite, CoreError> {
        let common = native_git_path(&repo.common_dir)?;
        // Prefer a key aliases share, but do not refuse a Git-valid checkout
        // just because the host cannot canonicalize its common directory.
        let common = fs::canonicalize(&common).unwrap_or(common);
        ActiveWrite::begin(common).ok_or(CoreError::WriteBusy)
    }

    /// The author Git would record (`git var`), or why there is none. With
    /// Git unable to determine it, the config tells which part to ask for.
    pub(crate) fn git_identity(
        &self,
        dir: &Path,
    ) -> Result<Result<AuthorIdentity, IdentityUnset>, CoreError> {
        if let Some(ident) = self.runner.effective_identity(dir)? {
            return Ok(Ok(AuthorIdentity {
                name: ident.name,
                email: ident.email,
            }));
        }
        let configured = self.runner.identity(dir)?;
        let (missing_name, missing_email) = (configured.name.is_none(), configured.email.is_none());
        // Both configured but Git still refuses (a blank or invalid value): ask for both.
        let both = !missing_name && !missing_email;
        Ok(Err(IdentityUnset {
            missing_name: missing_name || both,
            missing_email: missing_email || both,
        }))
    }

    /// Reads what the commit editor shows for a worktree: the staged set, the
    /// tip, Git's identity and the signing configuration. Read-only.
    ///
    /// An unset `user.name` or `user.email` does not fail the call: it is the
    /// `identity` field's [`IdentityUnset`], so the editor can still show the
    /// rest. A commit attempt is refused with it as [`CoreError::IdentityUnset`].
    pub fn commit_context(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
    ) -> Result<CommitContext, CoreError> {
        let (report, entry) = self.read_status(repo, worktree_path)?;
        let groups = report.groups();
        let mut snapshot = WriteSnapshot::from_status(&report);
        let dir = native_git_path(&entry.worktree.path)?;
        snapshot.bind_stage_review(
            self,
            repo.common_dir.clone(),
            entry.worktree.path.clone(),
            &groups,
            &dir,
        );
        let identity = self.git_identity(&dir)?;
        Ok(CommitContext {
            staged: StagedSummary::new(groups.staged),
            branch: report.branch,
            tip: self.runner.tip_commit(&dir)?,
            identity,
            signing: self.runner.signing_config(&dir)?,
            snapshot,
        })
    }
}

fn canonical(path: &GitPath) -> Option<PathBuf> {
    path.to_path_buf()
        .ok()
        .and_then(|path| fs::canonicalize(path).ok())
}

fn same_dir(left: &GitPath, right: &GitPath) -> bool {
    match (canonical(left), canonical(right)) {
        (Some(left), Some(right)) => left == right,
        _ => left == right,
    }
}

fn trim_trailing_slashes(mut bytes: &[u8]) -> &[u8] {
    while let Some(rest) = bytes.strip_suffix(b"/") {
        bytes = rest;
    }
    bytes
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

/// Whether two clone URLs name the same clone (`T14`): exact equality after
/// trimming surrounding whitespace, every trailing `/` and one trailing `.git`. The
/// rule in full, and what it deliberately does not normalise, is documented on
/// [`RepositoryService::is_clone_of`].
fn same_clone_url(left: &str, right: &str) -> bool {
    trimmed_clone_url(left) == trimmed_clone_url(right)
}

/// [`same_clone_url`]'s rule applied to one URL.
fn trimmed_clone_url(url: &str) -> &str {
    let url = url.trim().trim_end_matches('/');
    url.strip_suffix(".git").unwrap_or(url)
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

#[cfg(test)]
mod tests {
    use super::same_clone_url;

    #[test]
    fn clone_urls_match_after_trimming_whitespace_trailing_slashes_and_one_dot_git() {
        for (left, right) in [
            (
                "https://git.example.test/owner/repo",
                "https://git.example.test/owner/repo",
            ),
            (
                "https://git.example.test/owner/repo.git",
                "https://git.example.test/owner/repo",
            ),
            (
                "https://git.example.test/owner/repo/",
                "https://git.example.test/owner/repo",
            ),
            (
                "https://git.example.test/owner/repo.git/",
                "https://git.example.test/owner/repo",
            ),
            (
                "  https://git.example.test/owner/repo  ",
                "https://git.example.test/owner/repo",
            ),
            (
                "git@git.example.test:owner/repo.git",
                "git@git.example.test:owner/repo",
            ),
        ] {
            assert!(same_clone_url(left, right), "{left} vs {right}");
            assert!(same_clone_url(right, left), "{right} vs {left}");
        }
        // Nothing else is normalised: another path, another transport or another case is another clone.
        for (left, right) in [
            (
                "https://git.example.test/owner/repo",
                "https://git.example.test/owner/other",
            ),
            (
                "git@git.example.test:owner/repo",
                "ssh://git.example.test/owner/repo",
            ),
            (
                "https://git.example.test/owner/repo",
                "ssh://git.example.test/owner/repo",
            ),
            (
                "https://git.example.test/owner/repo",
                "https://git.example.test/OWNER/repo",
            ),
            ("https://git.example.test/owner/repo", ""),
        ] {
            assert!(!same_clone_url(left, right), "{left} vs {right}");
        }
    }
}

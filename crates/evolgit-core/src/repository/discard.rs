//! Unshipped Discard engine. The review fingerprints input but retains no
//! recoverable copy. The execution gate stays closed in production until D7.

use std::{
    collections::BTreeMap,
    fs::{self, File, Metadata},
    hash::{BuildHasher, Hash, Hasher, RandomState},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub use evolgit_git::runner::DiscardAction;
use evolgit_git::{
    path::GitPath,
    status::{BranchHead, ChangeKind, StatusEntry, Submodule},
    CancelToken,
};

use super::{
    diff::relative_path, native_git_path, stage::index_lock_collision, Repository,
    RepositoryService,
};
use crate::{
    wait_for_index_lock_with, CoreError, DiffContent, DiffSide, LockAttempt, LockWait,
    INDEX_LOCK_BACKOFF,
};

pub const DISCARD_UNAVAILABLE_REASON: &str =
    "Discard is unavailable because exact Undo has not been proven on Windows and WSL.";

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum DiscardScope {
    All,
    File(GitPath),
    Hunk {
        path: GitPath,
        side: DiffSide,
        index: usize,
        /// The exact-patch key returned by `worktree_diff` for this side.
        review: String,
    },
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct DiscardRequest {
    pub scope: DiscardScope,
    pub delete_new_files: bool,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct DiscardStep {
    pub action: DiscardAction,
    /// Literal paths relative to the preview's selected worktree.
    pub paths: Vec<GitPath>,
    /// Exact stdin for a reverse-apply command, absent for path actions.
    pub patch: Option<String>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct DiscardPreview {
    pub worktree: GitPath,
    pub steps: Vec<DiscardStep>,
    pub excluded_new_files: Vec<GitPath>,
    pub recovery_unavailable_reason: &'static str,
    pub review: String,
}

#[derive(Debug, Eq, PartialEq)]
pub struct DiscardEffect {
    pub path: GitPath,
    /// `None` means the index could not be observed; it is not "unchanged".
    pub index_changed: Option<bool>,
    /// `None` means the checkout could not be observed.
    pub worktree_changed: Option<bool>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct DiscardFailure {
    pub action: DiscardAction,
    pub error: CoreError,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct DiscardResult {
    /// Outcomes only for attempted paths, including paths of a failed command.
    pub effects: Vec<DiscardEffect>,
    /// Reviewed paths never passed to Git, in plan order. Excludes paths the
    /// user did not opt in to delete.
    pub unattempted_paths: Vec<GitPath>,
    /// A failed command stops the plan; its already applied effects are not undone.
    pub failure: Option<DiscardFailure>,
}

#[derive(Eq, Hash, PartialEq)]
struct Target {
    index_oid: Option<String>,
    index_mode: u32,
    working: Option<Fingerprint>,
}

struct Capture {
    root: PathBuf,
    head: (BranchHead, Option<String>),
    index: Option<Fingerprint>,
    targets: BTreeMap<GitPath, Target>,
    steps: Vec<DiscardStep>,
    excluded: Vec<GitPath>,
}

impl Capture {
    fn review(&self, repo: &Repository, worktree: &GitPath, request: &DiscardRequest) -> String {
        let input = (
            &repo.common_dir,
            worktree,
            request,
            &self.root,
            &self.head,
            &self.index,
            &self.targets,
            &self.steps,
            &self.excluded,
        );
        let a = REVIEW_HASH.hash_one((0u8, &input));
        let b = REVIEW_HASH.hash_one((1u8, &input));
        format!("{a:016x}{b:016x}")
    }
}

impl RepositoryService {
    /// Check D7 before an executor is chosen or a write slot is taken.
    pub fn require_discard_recovery(&self) -> Result<(), CoreError> {
        #[cfg(test)]
        if self.discard_enabled {
            return Ok(());
        }
        Err(CoreError::DiscardUnavailable)
    }

    pub fn worktree_discard_preview(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
        request: &DiscardRequest,
    ) -> Result<DiscardPreview, CoreError> {
        let entry = self.resolve_worktree(repo, worktree_path)?;
        let worktree = entry.worktree.path;
        let dir = native_git_path(&worktree)?;
        let lock = self.index_lock_path(&dir)?;
        let capture = self.capture_discard(&dir, &worktree, &lock, request)?;
        // Only check the capability when a reviewed command sends paths on
        // stdin. Reverse-apply, clean and excluded paths do not need it.
        if capture
            .steps
            .iter()
            .any(|step| step.action.args().contains(&"--pathspec-file-nul"))
            && !self.runner.supports_discard_pathspec_file()?
        {
            return Err(CoreError::DiscardMissingCapability);
        }
        Ok(DiscardPreview {
            review: capture.review(repo, &worktree, request),
            worktree,
            steps: capture.steps,
            excluded_new_files: capture.excluded,
            recovery_unavailable_reason: DISCARD_UNAVAILABLE_REASON,
        })
    }

    /// In-process write exclusion and the selected index lock are shared with
    /// staging and Commit. Git does not lock working files: another process
    /// can still write between our last check and Git's first write.
    pub fn worktree_discard(
        &self,
        repo: &Repository,
        worktree_path: &GitPath,
        request: &DiscardRequest,
        review: &str,
        mut on_lock: impl FnMut(LockAttempt, &Path),
    ) -> Result<DiscardResult, CoreError> {
        self.require_discard_recovery()?;
        let entry = self.resolve_worktree(repo, worktree_path)?;
        let worktree = &entry.worktree.path;
        let dir = native_git_path(worktree)?;
        let _write = self.begin_write(repo)?;
        let lock = self.index_lock_path(&dir)?;
        let guard = |on_lock: &mut dyn FnMut(LockAttempt, &Path)| {
            let mut next_attempt = 1;
            if wait_for_index_lock_with(
                &lock,
                &INDEX_LOCK_BACKOFF,
                &CancelToken::new(),
                |attempt| {
                    next_attempt = attempt.attempt + 1;
                    on_lock(attempt, &lock);
                },
            ) == LockWait::Held
            {
                return Err(CoreError::IndexLocked {
                    lock_path: lock.clone(),
                });
            }
            if !self.is_registered_checkout(repo, &entry.worktree, &dir) {
                return Err(CoreError::WorktreeMissing {
                    path: worktree.clone(),
                });
            }
            Ok(next_attempt)
        };
        let mut next_attempt = guard(&mut on_lock)?;
        let before_index = self.runner.discard_index_entries(&dir)?;
        let before_index = index_entries(&before_index)?;
        let recheck = || {
            self.capture_discard(&dir, worktree, &lock, request)
                .map_err(|error| match error {
                    CoreError::InvalidPath { .. } => CoreError::StaleDiscardReview,
                    other => other,
                })
        };
        let before = recheck()?;
        if before.review(repo, worktree, request) != review {
            return Err(CoreError::StaleDiscardReview);
        }

        let paths = before
            .steps
            .iter()
            .map(|step| {
                step.paths
                    .iter()
                    .map(relative_path)
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut result = DiscardResult::default();
        let mut attempted = Vec::new();
        for (i, (step, paths)) in before.steps.iter().zip(paths).enumerate() {
            // Bulk actions can contain several Git calls. Recheck the still
            // pending paths again after earlier steps (which changed the index).
            if i != 0 {
                let check = guard(&mut on_lock)
                    .and_then(|attempt| {
                        next_attempt = attempt;
                        recheck()
                    })
                    .and_then(|now| {
                        if now.root == before.root
                            && now.head == before.head
                            && now.steps == before.steps[i..]
                            && now.excluded == before.excluded
                            && now
                                .targets
                                .iter()
                                .all(|(path, target)| before.targets.get(path) == Some(target))
                        {
                            Ok(())
                        } else {
                            Err(CoreError::StaleDiscardReview)
                        }
                    });
                if let Err(error) = check {
                    result.failure = Some(DiscardFailure {
                        action: step.action,
                        error,
                    });
                    break;
                }
            }
            attempted.extend(step.paths.iter());
            let patch = step.patch.as_ref().map(|patch| patch.as_bytes().to_vec());
            if let Err(error) = self.runner.discard_paths(&dir, step.action, &paths, patch) {
                let error = if index_lock_collision(&error, &lock) {
                    on_lock(
                        LockAttempt {
                            attempt: next_attempt,
                            max: INDEX_LOCK_BACKOFF.len() as u32 + 1,
                        },
                        &lock,
                    );
                    CoreError::IndexLocked {
                        lock_path: lock.clone(),
                    }
                } else {
                    error.into()
                };
                result.failure = Some(DiscardFailure {
                    action: step.action,
                    error,
                });
                break;
            }
        }
        result.unattempted_paths = before
            .steps
            .iter()
            .flat_map(|step| &step.paths)
            .skip(attempted.len())
            .cloned()
            .collect();
        if attempted.is_empty() {
            return Ok(result);
        }

        // A nonzero Git exit does not establish that no files were changed.
        // Observe both sides, even for the failed command. Never inspect a
        // replacement checkout or say an unobservable path stayed unchanged.
        let same_checkout = self.is_registered_checkout(repo, &entry.worktree, &dir)
            && fs::canonicalize(&dir).is_ok_and(|root| root == before.root);
        let after_index = same_checkout
            .then(|| self.runner.discard_index_entries(&dir).ok())
            .flatten();
        let after_index = after_index
            .as_deref()
            .and_then(|bytes| index_entries(bytes).ok());
        for path in attempted {
            let working = same_checkout
                .then(|| working_file(&before.root, path).ok())
                .flatten();
            result.effects.push(DiscardEffect {
                path: path.clone(),
                index_changed: after_index
                    .as_ref()
                    .map(|after| before_index.get(path.as_bytes()) != after.get(path.as_bytes())),
                worktree_changed: working.map(|now| now != before.targets[path].working),
            });
        }
        Ok(result)
    }

    fn capture_discard(
        &self,
        dir: &Path,
        worktree: &GitPath,
        lock: &Path,
        request: &DiscardRequest,
    ) -> Result<Capture, CoreError> {
        let root = fs::canonicalize(dir).map_err(|error| unreadable(worktree, error))?;
        let index_dir = lock.parent().ok_or(CoreError::StaleDiscardReview)?;
        let index_dir = fs::canonicalize(index_dir).map_err(|error| unreadable(worktree, error))?;
        let index_path = index_dir.join("index");
        let read_index = || fingerprint(&index_path).map_err(|error| unreadable(worktree, error));
        let index = read_index()?;
        let report = self.status_report(dir)?;
        let selected = match &request.scope {
            DiscardScope::All => None,
            DiscardScope::File(path) | DiscardScope::Hunk { path, .. } => {
                relative_path(path)?;
                Some(path)
            }
        };
        let mut changes = BTreeMap::<DiscardAction, Vec<GitPath>>::new();
        let mut targets = BTreeMap::new();
        let mut excluded = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut patch = None;
        for entry in &report.entries {
            let path = match entry {
                StatusEntry::Ignored { .. } => continue,
                StatusEntry::Ordinary { path, .. }
                | StatusEntry::Untracked { path }
                | StatusEntry::Unmerged { path, .. } => path,
                StatusEntry::Renamed {
                    path,
                    original_path,
                    ..
                } => {
                    if selected == Some(original_path) {
                        return Err(unsupported(original_path));
                    }
                    path
                }
            };
            if selected.is_some_and(|selected| path != selected) {
                continue;
            }
            if !seen.insert(path) {
                return Err(unsupported(path));
            }
            let (action, index_oid, index_mode, working_mode) = match entry {
                StatusEntry::Untracked { .. } => {
                    if matches!(request.scope, DiscardScope::Hunk { .. }) {
                        return Err(unsupported(path));
                    }
                    (DiscardAction::DeleteUntracked, None, 0, None)
                }
                StatusEntry::Ordinary {
                    xy,
                    modes,
                    oids,
                    submodule: Submodule::None,
                    ..
                } => {
                    let action = if let DiscardScope::Hunk {
                        side,
                        index,
                        review,
                        ..
                    } = &request.scope
                    {
                        // Applying a hunk also applies its header. Reject file
                        // creates, deletes and mode changes before looking up
                        // the patch key. An unstaged hunk compares index to
                        // checkout, regardless of earlier staged mode changes.
                        let (old_mode, new_mode) = match side {
                            DiffSide::Staged => (modes[0], modes[1]),
                            DiffSide::Unstaged => (modes[1], modes[2]),
                            DiffSide::Untracked => return Err(unsupported(path)),
                        };
                        if modes.contains(&0) || old_mode != new_mode {
                            return Err(unsupported(path));
                        }
                        let action = match side {
                            DiffSide::Staged
                                if xy.index == ChangeKind::Modified
                                    && xy.worktree == ChangeKind::Unmodified =>
                            {
                                DiscardAction::ReverseStagedHunk
                            }
                            DiffSide::Unstaged if xy.worktree == ChangeKind::Modified => {
                                DiscardAction::ReverseUnstagedHunk
                            }
                            _ => return Err(unsupported(path)),
                        };
                        let diff =
                            self.diff_from_status(worktree, &report.groups(), *side, path)?;
                        if diff.hunk_review.as_ref() != Some(review) {
                            return Err(CoreError::StaleDiscardReview);
                        }
                        let DiffContent::Patch { header, hunks } = diff.content else {
                            return Err(unsupported(path));
                        };
                        let hunk = hunks.get(*index).ok_or(CoreError::StaleDiscardReview)?;
                        patch = Some(header + &hunk.text);
                        action
                    } else if modes[0] != 0 {
                        DiscardAction::RestoreHead
                    } else {
                        DiscardAction::DeleteStagedNew
                    };
                    if !modes
                        .iter()
                        .all(|mode| matches!(mode, 0 | 0o100644 | 0o100755))
                    {
                        return Err(unsupported(path));
                    }
                    (action, Some(oids[1].clone()), modes[1], Some(modes[2]))
                }
                _ => return Err(unsupported(path)),
            };
            if matches!(
                action,
                DiscardAction::DeleteStagedNew | DiscardAction::DeleteUntracked
            ) && !request.delete_new_files
            {
                excluded.push(path.clone());
                continue;
            }
            let working = working_file(&root, path)?;
            if working.is_some() != working_mode.is_none_or(|mode| mode != 0) {
                return Err(CoreError::StaleDiscardReview);
            }
            changes.entry(action).or_default().push(path.clone());
            targets.insert(
                path.clone(),
                Target {
                    index_oid,
                    index_mode,
                    working,
                },
            );
        }
        if let Some(path) = selected.filter(|_| seen.is_empty()) {
            return Err(unsupported(path));
        }
        if index != read_index()? {
            return Err(CoreError::StaleDiscardReview);
        }
        let head = (report.branch.head, report.branch.oid);
        let mut steps = Vec::new();
        for (action, mut paths) in changes {
            paths.sort();
            if action != DiscardAction::DeleteUntracked {
                steps.push(DiscardStep {
                    action,
                    paths,
                    patch: patch.take(),
                });
                continue;
            }
            // `git clean` has no pathspec-from-file support. Bound the argv
            // portion for paths well below Windows' 32,767 UTF-16 unit limit,
            // allowing for quoting/escaping and the fixed runner arguments.
            // Keep each invocation in the reviewed plan so it is rechecked
            // and its attempted effects can be distinguished from later batches.
            const CLEAN_ARG_BUDGET: usize = 16_384;
            let mut batch = Vec::new();
            let mut used = 0;
            for path in paths {
                let cost = 2 * path.as_bytes().len() + 3;
                if cost > CLEAN_ARG_BUDGET {
                    return Err(unsupported(&path));
                }
                if used + cost > CLEAN_ARG_BUDGET {
                    steps.push(DiscardStep {
                        action,
                        paths: std::mem::take(&mut batch),
                        patch: None,
                    });
                    used = 0;
                }
                batch.push(path);
                used += cost;
            }
            steps.push(DiscardStep {
                action,
                paths: batch,
                patch: None,
            });
        }
        excluded.sort();
        Ok(Capture {
            root,
            head,
            index,
            targets,
            steps,
            excluded,
        })
    }
}

fn unsupported(path: &GitPath) -> CoreError {
    CoreError::InvalidPath {
        reason: format!("Discard does not support this change or scope: {path}"),
    }
}

fn unreadable(path: &GitPath, error: io::Error) -> CoreError {
    CoreError::InvalidPath {
        reason: format!("Cannot verify Discard input {path}: {error}"),
    }
}

/// The comparison uses the mode, oid and stage fields, not display paths.
fn index_entries(bytes: &[u8]) -> Result<BTreeMap<&[u8], Vec<&[u8]>>, CoreError> {
    let mut entries = BTreeMap::<_, Vec<_>>::new();
    let malformed = || CoreError::GitFailed {
        code: None,
        stderr: "Malformed Git index listing".into(),
    };
    for record in bytes.split_inclusive(|&byte| byte == 0) {
        let record = record.strip_suffix(b"\0").ok_or_else(malformed)?;
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(malformed)?;
        entries
            .entry(&record[tab + 1..])
            .or_default()
            .push(&record[..tab]);
    }
    Ok(entries)
}

static REVIEW_HASH: LazyLock<RandomState> = LazyLock::new(RandomState::new);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Fingerprint {
    mode: u32,
    len: u64,
    digest: [u64; 2],
}

fn working_file(root: &Path, path: &GitPath) -> Result<Option<Fingerprint>, CoreError> {
    let relative = relative_path(path)?;
    fingerprint(&root.join(relative)).map_err(|error| unreadable(path, error))
}

pub(super) fn check_ancestors(path: &Path) -> io::Result<()> {
    // Check existing ancestors even for absent targets, where Git restore
    // could create the leaf. Do not use a directory or link as a pathspec.
    for parent in path.ancestors().skip(1) {
        match fs::canonicalize(parent) {
            Ok(canonical) if canonical == parent => break,
            Ok(_) => return Err(io::Error::other("path traverses a link")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn fingerprint(path: &Path) -> io::Result<Option<Fingerprint>> {
    check_ancestors(path)?;
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && fs::canonicalize(path)? == path => meta,
        Ok(_) => return Err(io::Error::other("path is not a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    regular_fingerprint(path, &meta).map(Some)
}

pub(super) fn regular_fingerprint(path: &Path, meta: &Metadata) -> io::Result<Fingerprint> {
    let mut file = File::open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || !same_file(meta, &opened) || fs::canonicalize(path)? != path {
        return Err(io::Error::other("path changed while opening"));
    }
    let mut a = REVIEW_HASH.build_hasher();
    let mut b = REVIEW_HASH.build_hasher();
    a.write_u8(2);
    b.write_u8(3);
    let mut left = opened.len();
    let mut chunk = [0; 8192];
    while left != 0 {
        let n = left.min(chunk.len() as u64) as usize;
        file.read_exact(&mut chunk[..n])?;
        a.write(&chunk[..n]);
        b.write(&chunk[..n]);
        left -= n as u64;
    }
    if file.read(&mut chunk[..1])? != 0 || !same_file(&opened, &fs::symlink_metadata(path)?) {
        return Err(io::Error::other("file changed while reading"));
    }
    Ok(Fingerprint {
        mode: file_mode(&opened),
        len: opened.len(),
        digest: [a.finish(), b.finish()],
    })
}

pub(super) fn same_file(a: &Metadata, b: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (a.dev(), a.ino(), a.ctime(), a.ctime_nsec())
            != (b.dev(), b.ino(), b.ctime(), b.ctime_nsec())
        {
            return false;
        }
    }
    a.len() == b.len() && file_mode(a) == file_mode(b) && a.modified().ok() == b.modified().ok()
}

#[cfg(unix)]
fn file_mode(meta: &Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt;
    meta.mode()
}

#[cfg(not(unix))]
fn file_mode(meta: &Metadata) -> u32 {
    u32::from(meta.permissions().readonly())
}

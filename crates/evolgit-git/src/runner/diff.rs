//! Read one file's patch without external diff drivers or text conversion.

use std::path::Path;

use super::{GitError, GitRunner};

/// Cap each raw detail read, including patch headers; never return a truncated
/// patch. The agent's 32 MiB response frame also has room for JSON escaping
/// (up to six bytes per raw byte) and per-hunk metadata.
pub const MAX_DIFF_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiffContent {
    Patch {
        /// Exact Git patch header, including any rename/mode metadata.
        header: String,
        hunks: Vec<PatchHunk>,
    },
    Untracked {
        text: String,
    },
    Unavailable {
        reason: DiffUnavailable,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PatchHunk {
    pub old_start: u64,
    pub old_lines: u64,
    pub new_start: u64,
    pub new_lines: u64,
    /// Exact unified hunk, including its header and no-final-newline markers.
    pub text: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiffUnavailable {
    Binary,
    NonUtf8,
    TooLarge,
    NoPatch,
    Unsupported,
    Unreadable,
}

impl From<DiffUnavailable> for DiffContent {
    fn from(reason: DiffUnavailable) -> Self {
        Self::Unavailable { reason }
    }
}

impl DiffContent {
    pub fn from_untracked(bytes: Vec<u8>) -> Self {
        match text(bytes) {
            Ok(text) => Self::Untracked { text },
            Err(reason) => reason.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatchSide {
    Staged,
    Unstaged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatchPaths<'a> {
    Single(&'a Path),
    Rename { original: &'a Path, path: &'a Path },
    Copy { original: &'a Path, path: &'a Path },
}

impl GitRunner {
    /// Reads a patch for paths selected from this worktree's status. Path
    /// identity comes from porcelain, not from Git's quoted patch header.
    pub fn file_patch(
        &self,
        worktree: &Path,
        side: PatchSide,
        paths: PatchPaths<'_>,
    ) -> Result<DiffContent, GitError> {
        let mut command = self.command(
            worktree,
            &[
                "-c",
                "core.quotePath=true",
                "--literal-pathspecs",
                "diff",
                "--patch",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--no-relative",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--full-index",
                "--unified=3",
                "--inter-hunk-context=0",
                "--ignore-submodules=all",
            ],
        );
        // These affect only this read: the requested paths must be literal,
        // and the hunk format must not depend on diff environment settings.
        for key in [
            "GIT_GLOB_PATHSPECS",
            "GIT_NOGLOB_PATHSPECS",
            "GIT_ICASE_PATHSPECS",
            "GIT_DIFF_OPTS",
        ] {
            command.env_remove(key);
        }
        if side == PatchSide::Staged {
            command.arg("--cached");
        }
        match paths {
            PatchPaths::Single(path) => command.args(["--no-renames", "--"]).arg(path),
            PatchPaths::Rename { original, path } => command
                .args(["--find-renames", "--"])
                .arg(original)
                .arg(path),
            // The source can itself be modified. Include it for detection but
            // do not send its separate modification to the one-patch parser.
            PatchPaths::Copy { original, path } => command
                .args([
                    "--find-copies",
                    "--find-copies-harder",
                    "--diff-filter=C",
                    "--",
                ])
                .arg(original)
                .arg(path),
        };

        match Self::execute_command(
            worktree,
            &mut command,
            self.timeout,
            self.max_output.min(MAX_DIFF_BYTES),
        ) {
            Ok(output) => Ok(parse_patch(output.stdout).unwrap_or_else(DiffContent::from)),
            Err(GitError::OutputTooLarge { .. }) => Ok(DiffUnavailable::TooLarge.into()),
            Err(error) => Err(error),
        }
    }
}

fn text(bytes: Vec<u8>) -> Result<String, DiffUnavailable> {
    if bytes.len() > MAX_DIFF_BYTES {
        return Err(DiffUnavailable::TooLarge);
    }
    if bytes.contains(&0) {
        return Err(DiffUnavailable::Binary);
    }
    String::from_utf8(bytes).map_err(|_| DiffUnavailable::NonUtf8)
}

fn parse_patch(bytes: Vec<u8>) -> Result<DiffContent, DiffUnavailable> {
    let patch = text(bytes)?;
    if patch.is_empty() {
        return Err(DiffUnavailable::NoPatch);
    }
    let mut lines = patch.split_inclusive('\n');
    let first = lines
        .next()
        .filter(|line| line.starts_with("diff --git "))
        .ok_or(DiffUnavailable::Unsupported)?;

    let mut header_len = patch.len();
    let mut hunks: Vec<PatchHunk> = Vec::new();
    let mut start = first.len();
    for line in lines {
        if line.starts_with("diff --git ") {
            // A single pathspec can still produce several file patches (e.g.
            // a type change). Do not combine their headers and hunks.
            return Err(DiffUnavailable::Unsupported);
        }
        if let Some(ranges) = line.strip_prefix("@@ -") {
            let (old, rest) = ranges
                .split_once(" +")
                .ok_or(DiffUnavailable::Unsupported)?;
            let (new, _) = rest.split_once(" @@").ok_or(DiffUnavailable::Unsupported)?;
            let (old_start, old_lines) = range(old).ok_or(DiffUnavailable::Unsupported)?;
            let (new_start, new_lines) = range(new).ok_or(DiffUnavailable::Unsupported)?;
            if hunks.is_empty() {
                header_len = start;
            }
            hunks.push(PatchHunk {
                old_start,
                old_lines,
                new_start,
                new_lines,
                text: String::new(),
            });
        }
        if let Some(hunk) = hunks.last_mut() {
            hunk.text.push_str(line);
        } else if line.starts_with("Binary files ") || line == "GIT binary patch\n" {
            return Err(DiffUnavailable::Binary);
        }
        start += line.len();
    }
    Ok(DiffContent::Patch {
        header: patch[..header_len].into(),
        hunks,
    })
}

fn range(text: &str) -> Option<(u64, u64)> {
    let (start, count) = text.split_once(',').unwrap_or((text, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

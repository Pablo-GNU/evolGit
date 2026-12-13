//! Discard plans are built from Git status and diffs, never from preview text.

use std::{
    io,
    path::{Path, PathBuf},
};

use super::{parse_version, GitError, GitRunner};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum DiscardAction {
    RestoreHead,
    DeleteStagedNew,
    DeleteUntracked,
    ReverseUnstagedHunk,
    ReverseStagedHunk,
}

impl DiscardAction {
    /// Git arguments after the shared runner setup. `restore` and `rm` take
    /// NUL-delimited paths on stdin, `clean` takes literal argv paths, and
    /// `apply` takes the generated patch on stdin.
    pub fn args(self) -> &'static [&'static str] {
        match self {
            Self::RestoreHead => &[
                "--literal-pathspecs",
                "restore",
                "--source=HEAD",
                "--staged",
                "--worktree",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
                "--",
            ],
            Self::DeleteStagedNew => &[
                "--literal-pathspecs",
                "rm",
                "-f",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
                "--",
            ],
            Self::DeleteUntracked => &["--literal-pathspecs", "clean", "-f", "--"],
            Self::ReverseUnstagedHunk => &[
                "-c",
                "apply.ignoreWhitespace=no",
                "apply",
                "-R",
                "--recount",
                "--whitespace=nowarn",
                "-",
            ],
            Self::ReverseStagedHunk => &[
                "-c",
                "apply.ignoreWhitespace=no",
                "apply",
                "-R",
                "--index",
                "--whitespace=nowarn",
                "-",
            ],
        }
    }
}

impl GitRunner {
    /// The Git currently on PATH must support literal paths on stdin for
    /// `restore` and `rm`. Open's capability snapshot can predate a Git update.
    pub fn supports_discard_pathspec_file(&self) -> Result<bool, GitError> {
        Ok(parse_version(&self.version()?.stdout)?.numbers() >= (2, 26, 0))
    }

    /// A read-only view of the index's actual entries (including all conflict
    /// stages). The core compares entries rather than cache/stat byte churn
    /// when reporting what the action changed.
    pub fn discard_index_entries(&self, dir: &Path) -> Result<Vec<u8>, GitError> {
        Ok(self.execute(dir, &["ls-files", "--stage", "-z"])?.stdout)
    }

    pub fn discard_paths(
        &self,
        dir: &Path,
        action: DiscardAction,
        paths: &[PathBuf],
        patch: Option<Vec<u8>>,
    ) -> Result<(), GitError> {
        let literal_command = |args: &[&str]| {
            let mut command = self.command(dir, args);
            for key in [
                "GIT_GLOB_PATHSPECS",
                "GIT_NOGLOB_PATHSPECS",
                "GIT_ICASE_PATHSPECS",
            ] {
                command.env_remove(key);
            }
            command
        };
        let mut command = literal_command(action.args());
        let input = match action {
            DiscardAction::ReverseUnstagedHunk => patch,
            DiscardAction::ReverseStagedHunk => {
                let [path] = paths else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Staged hunk discard requires exactly one path",
                    )
                    .into());
                };
                // The caller has rechecked the review while holding the write
                // slot. Read-only status leaves verified stat data in memory;
                // apply --index can reject identical bytes using the stale
                // on-disk stat data. Refresh only this literal path, without
                // staging any content or weakening apply's index check.
                let mut refresh =
                    literal_command(&["--literal-pathspecs", "add", "--refresh", "--"]);
                refresh.arg(path);
                Self::execute_command(dir, &mut refresh, self.timeout, self.max_output)?;
                patch
            }
            _ => {
                // An empty `clean` path list is unscoped, and NUL is a
                // delimiter, not a path byte when passed in a pathspec file.
                if paths.is_empty()
                    || paths.iter().any(|path| {
                        let bytes = path.as_os_str().as_encoded_bytes();
                        bytes.is_empty() || bytes.contains(&0)
                    })
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Invalid Discard path list",
                    )
                    .into());
                }
                if action == DiscardAction::DeleteUntracked {
                    command.args(paths);
                    None
                } else {
                    let mut input = Vec::new();
                    for path in paths {
                        input.extend_from_slice(path.as_os_str().as_encoded_bytes());
                        input.push(0);
                    }
                    Some(input)
                }
            }
        };
        Self::execute_command_with_input(dir, &mut command, self.timeout, self.max_output, input)?;
        Ok(())
    }
}

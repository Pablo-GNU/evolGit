//! Discard plans are built from Git status and diffs, never from preview text.

use std::path::{Path, PathBuf};

use super::{GitError, GitRunner};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum DiscardAction {
    RestoreHead,
    DeleteStagedNew,
    DeleteUntracked,
    ReverseUnstagedHunk,
    ReverseStagedHunk,
}

impl DiscardAction {
    /// Git arguments after the shared runner setup. For path actions append
    /// the literal paths; for hunk actions pass the generated patch on stdin.
    pub fn args(self) -> &'static [&'static str] {
        match self {
            Self::RestoreHead => &[
                "--literal-pathspecs",
                "restore",
                "--source=HEAD",
                "--staged",
                "--worktree",
                "--",
            ],
            Self::DeleteStagedNew => &["--literal-pathspecs", "rm", "-f", "--"],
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
        let mut command = self.command(dir, action.args());
        for key in [
            "GIT_GLOB_PATHSPECS",
            "GIT_NOGLOB_PATHSPECS",
            "GIT_ICASE_PATHSPECS",
        ] {
            command.env_remove(key);
        }
        if patch.is_none() {
            command.args(paths);
        }
        Self::execute_command_with_input(dir, &mut command, self.timeout, self.max_output, patch)?;
        Ok(())
    }
}

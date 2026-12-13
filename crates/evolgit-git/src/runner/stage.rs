//! Fixed argument arrays for index-only changes.

use std::path::Path;

use super::{GitError, GitRunner};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StageDirection {
    Stage,
    Unstage,
}

impl GitRunner {
    /// Update the whole index, or the literal path (both paths for a rename).
    pub fn stage_paths(
        &self,
        dir: &Path,
        direction: StageDirection,
        path: Option<&Path>,
        original: Option<&Path>,
        unborn: bool,
    ) -> Result<(), GitError> {
        let args: &[&str] = match (direction, path, unborn) {
            (StageDirection::Stage, None, _) => &["add", "-A"],
            (StageDirection::Stage, Some(_), _) => &["--literal-pathspecs", "add", "-A", "--"],
            // There is no HEAD to restore from. Only remove index entries,
            // even when a file has been edited again since it was staged.
            (StageDirection::Unstage, _, true) => &[
                "--literal-pathspecs",
                "rm",
                "--cached",
                "-r",
                "-f",
                "--quiet",
                "--ignore-unmatch",
                "--",
            ],
            (StageDirection::Unstage, _, false) => {
                &["--literal-pathspecs", "restore", "--staged", "--"]
            }
        };
        let mut command = self.command(dir, args);
        for key in [
            "GIT_GLOB_PATHSPECS",
            "GIT_NOGLOB_PATHSPECS",
            "GIT_ICASE_PATHSPECS",
        ] {
            command.env_remove(key);
        }
        if let Some(path) = path {
            command.arg(path);
            if let Some(original) = original {
                command.arg(original);
            }
        } else if direction == StageDirection::Unstage {
            command.arg(".");
        }
        Self::execute_command(dir, &mut command, self.timeout, self.max_output)?;
        Ok(())
    }

    /// The caller constructs the patch from the current Git diff, not from
    /// request bytes. Only the index changes, even when reversing a hunk.
    pub fn apply_index_hunk(
        &self,
        dir: &Path,
        direction: StageDirection,
        patch: Vec<u8>,
    ) -> Result<(), GitError> {
        let mut command = self.command(
            dir,
            &[
                "-c",
                "apply.ignoreWhitespace=no",
                "apply",
                "--cached",
                "--whitespace=nowarn",
            ],
        );
        if direction == StageDirection::Unstage {
            command.arg("--reverse");
        }
        command.arg("-");
        Self::execute_command_with_input(
            dir,
            &mut command,
            self.timeout,
            self.max_output,
            Some(patch),
        )?;
        Ok(())
    }
}

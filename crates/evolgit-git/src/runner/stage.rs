//! Fixed argument arrays for index-only changes and exact patch review keys.

use std::{io, path::Path};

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
    ) -> Result<(), GitError> {
        let args: &[&str] = match (direction, path) {
            (StageDirection::Stage, None) => &["add", "-A"],
            (StageDirection::Stage, Some(_)) => &["--literal-pathspecs", "add", "-A", "--"],
            (StageDirection::Unstage, _) => &["--literal-pathspecs", "restore", "--staged", "--"],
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

    /// Compact identity for an exact patch and its scope. Without `-w`, Git
    /// hashes stdin without creating an object or applying any file filters.
    pub fn patch_review_key(&self, dir: &Path, scoped_patch: Vec<u8>) -> Result<String, GitError> {
        let mut command = self.command(dir, &["hash-object", "--no-filters", "--stdin"]);
        let output = Self::execute_command_with_input(
            dir,
            &mut command,
            self.timeout,
            self.max_output,
            Some(scoped_patch),
        )?;
        let key = std::str::from_utf8(&output.stdout)
            .ok()
            .map(str::trim_end)
            .filter(|s| matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| io::Error::other("Git did not return a patch object id"))?;
        Ok(key.into())
    }
}

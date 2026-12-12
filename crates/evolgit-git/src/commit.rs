//! Write path: `git commit`, separate from the read-only [`crate::GitRunner`] (D1).
//!
//! The message travels on stdin (`git commit -F -`), never as an argument or a
//! file (D2). The argv is built from a typed [`CommitPlan`] in one function
//! ([`CommitPlan::args`]) and the stdin text in another
//! ([`CommitPlan::final_message`]) so that a preview and the executed command
//! agree (D3). Co-authors are lines of that text, never `--trailer` arguments
//! (D16): no repository trailer configuration (aliases, `ifExists`, `cmd`) can
//! drop or rewrite them.

#[cfg(test)]
mod tests;

use crate::{
    runner::{remove_repository_environment, GitError},
    stream::{self, CancelToken, Exit, OutputChunk, RetainedOutput},
};
use std::{
    ffi::OsString,
    fmt, io,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CommitMode {
    /// A new commit on top of HEAD.
    #[default]
    New,
    /// `--amend`: replace the tip with the staged changes.
    Amend,
    /// `--amend --only` with no paths: new message, same tree.
    Reword,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Signing {
    /// No flag: follow Git configuration.
    #[default]
    FollowConfig,
    Sign,
    NoSign,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoAuthor {
    pub name: String,
    pub email: String,
}

impl CoAuthor {
    /// Parses `Name <email>`.
    pub fn parse(text: &str) -> Result<Self, PlanError> {
        let invalid = || PlanError::CoAuthorFormat;
        let rest = text.trim().strip_suffix('>').ok_or_else(invalid)?;
        let (name, email) = rest.rsplit_once('<').ok_or_else(invalid)?;
        let co_author = Self {
            name: name.trim().into(),
            email: email.into(),
        };
        if co_author.is_valid() {
            Ok(co_author)
        } else {
            Err(invalid())
        }
    }

    /// Text that cannot alter the trailer line or its `Name <email>` shape.
    fn is_valid(&self) -> bool {
        let plain = |text: &str| {
            !text
                .chars()
                .any(|c| c.is_control() || matches!(c, '<' | '>'))
        };
        !self.name.is_empty()
            && self.name == self.name.trim()
            && plain(&self.name)
            && !self.email.is_empty()
            && plain(&self.email)
            && !self.email.chars().any(char::is_whitespace)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CommitPlan {
    pub message: String,
    pub mode: CommitMode,
    /// `--reset-author`; only with [`CommitMode::Amend`] or [`CommitMode::Reword`].
    pub reset_author: bool,
    /// `--no-verify`: skips `pre-commit` and `commit-msg` only.
    pub skip_hooks: bool,
    pub sign_off: bool,
    pub signing: Signing,
    pub allow_empty: bool,
    pub co_authors: Vec<CoAuthor>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PlanError {
    EmptyMessage,
    MessageContainsNul,
    ResetAuthorWithoutAmend,
    /// Zero-based position in [`CommitPlan::co_authors`].
    InvalidCoAuthor {
        index: usize,
    },
    /// Text given to [`CoAuthor::parse`] that is not `Name <email>`.
    CoAuthorFormat,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyMessage => f.write_str("The commit message is empty"),
            Self::MessageContainsNul => f.write_str("The commit message contains a NUL character"),
            Self::ResetAuthorWithoutAmend => {
                f.write_str("Resetting the author only applies when amending")
            }
            Self::CoAuthorFormat => f.write_str("A co-author must be written as Name <email>"),
            Self::InvalidCoAuthor { index } => {
                write!(f, "Co-author {} is not in the form Name <email>", index + 1)
            }
        }
    }
}

impl std::error::Error for PlanError {}

impl CommitPlan {
    /// The message as sent on stdin: the typed message with one
    /// `Co-authored-by: Name <email>` line per co-author, in a trailer block at
    /// the end. The block is separated from the body by a blank line unless the
    /// message already ends in a trailer block, which is then extended. A line
    /// is skipped only when the identical line is already in the message (or
    /// was just added). Leading blank lines, which Git strips, are dropped so
    /// the subject is never taken for part of the trailer block. Without
    /// co-authors the message is returned as typed.
    pub fn final_message(&self) -> Result<String, PlanError> {
        self.validate()?;
        let mut lines: Vec<String> = Vec::new();
        for co_author in &self.co_authors {
            let line = format!("Co-authored-by: {} <{}>", co_author.name, co_author.email);
            if !self.message.lines().any(|l| l == line) && !lines.contains(&line) {
                lines.push(line);
            }
        }
        if lines.is_empty() {
            return Ok(self.message.clone());
        }
        // Git strips leading blank lines: the first line left is the subject.
        let blank = self
            .message
            .split_inclusive('\n')
            .take_while(|line| line.trim().is_empty())
            .map(str::len)
            .sum();
        let body = self.message[blank..].trim_end();
        let mut message = body.to_owned();
        message.push_str(if ends_in_trailer_block(body) {
            "\n"
        } else {
            "\n\n"
        });
        for line in lines {
            message.push_str(&line);
            message.push('\n');
        }
        Ok(message)
    }

    pub fn validate(&self) -> Result<(), PlanError> {
        if self.message.trim().is_empty() {
            return Err(PlanError::EmptyMessage);
        }
        if self.message.contains('\0') {
            return Err(PlanError::MessageContainsNul);
        }
        if self.reset_author && self.mode == CommitMode::New {
            return Err(PlanError::ResetAuthorWithoutAmend);
        }
        match self.co_authors.iter().position(|c| !c.is_valid()) {
            Some(index) => Err(PlanError::InvalidCoAuthor { index }),
            None => Ok(()),
        }
    }

    /// Arguments after the global options, starting with `commit`. The message
    /// is not among them: it travels on stdin (`-F -`).
    pub fn args(&self) -> Result<Vec<String>, PlanError> {
        self.validate()?;
        let mut args: Vec<String> = ["commit", "-F", "-"].map(Into::into).into();
        let mut flag = |on: bool, flag: &str| {
            if on {
                args.push(flag.into());
            }
        };
        flag(self.mode != CommitMode::New, "--amend");
        flag(self.mode == CommitMode::Reword, "--only");
        flag(self.reset_author, "--reset-author");
        flag(self.skip_hooks, "--no-verify");
        flag(self.sign_off, "-s");
        flag(self.signing == Signing::Sign, "-S");
        flag(self.signing == Signing::NoSign, "--no-gpg-sign");
        flag(self.allow_empty, "--allow-empty");
        Ok(args)
    }
}

/// Whether the last paragraph, which is not the first, is made only of
/// `Token: value` lines and their indented continuations.
fn ends_in_trailer_block(body: &str) -> bool {
    let lines: Vec<&str> = body.lines().collect();
    let Some(blank) = lines.iter().rposition(|line| line.trim().is_empty()) else {
        return false;
    };
    let block = &lines[blank + 1..];
    !block.is_empty()
        && block.iter().enumerate().all(|(at, line)| {
            if line.starts_with([' ', '\t']) {
                return at > 0;
            }
            line.split_once(':').is_some_and(|(token, _)| {
                !token.is_empty() && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            })
        })
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum CommitError {
    Plan(PlanError),
    Git(GitError),
}

impl fmt::Display for CommitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plan(error) => error.fmt(f),
            Self::Git(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for CommitError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommitStatus {
    Committed,
    /// Git or a hook refused; `code` is `None` when a signal ended Git.
    Failed {
        code: Option<i32>,
    },
    /// Cancel stopped the process tree. Git may have finished the commit
    /// before the signal arrived: read HEAD and the index to know.
    Cancelled,
    /// Cancel left part of Git's process tree alive; the commit may exist.
    CancelIncomplete,
    /// A reword committed at this HEAD but a hook changed the tree. Nothing is undone.
    RewordChangedTree {
        new_head: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitOutcome {
    pub status: CommitStatus,
    pub output: RetainedOutput,
    /// Cancel was requested but part of Git's process tree is still alive.
    /// Set whatever `status` is: a commit that finished before the cancel
    /// stays `Committed`.
    pub cancel_incomplete: bool,
    /// A reword committed, but the tree could not be read afterwards to see
    /// whether a hook changed it: the status stays `Committed`, unverified.
    pub tree_check_failed: bool,
}

/// Runs `git commit` for a [`CommitPlan`].
#[derive(Clone, Debug)]
pub struct CommitRunner {
    program: PathBuf,
    retained_limit: usize,
    kill_program: PathBuf,
}

impl Default for CommitRunner {
    fn default() -> Self {
        Self {
            program: PathBuf::from("git"),
            retained_limit: 256 * 1024,
            kill_program: Path::new(if Path::new("/bin/kill").exists() {
                "/bin/kill"
            } else {
                "kill"
            })
            .into(),
        }
    }
}

impl CommitRunner {
    /// Uses Git from PATH and keeps the last 256 KiB of each output stream.
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the trusted Git executable for embedding or testing. Not exposed through IPC.
    pub fn with_program(mut self, program: PathBuf) -> Self {
        self.program = program;
        self
    }

    /// Sets how many bytes of each output stream the outcome retains.
    pub fn with_retained_limit(mut self, limit: usize) -> Self {
        self.retained_limit = limit;
        self
    }

    /// Overrides the `kill` helper Cancel signals processes with. Not exposed through IPC.
    pub fn with_kill_program(mut self, program: PathBuf) -> Self {
        self.kill_program = program;
        self
    }

    /// The full argument array, without the program.
    pub fn argv(&self, dir: &Path, plan: &CommitPlan) -> Result<Vec<OsString>, PlanError> {
        let commit = plan.args()?;
        let mut argv: Vec<OsString> = ["-c", "color.ui=false", "--no-pager", "-C"]
            .map(OsString::from)
            .into();
        argv.push(dir.into());
        argv.extend(commit.into_iter().map(OsString::from));
        Ok(argv)
    }

    /// The environment rules of the read-only runner (D2) minus what a write
    /// must not set: the locale stays the caller's so hooks run as in the
    /// user's terminal (nothing here parses Git's text), and the optional-locks
    /// and lazy-fetch switches are left alone because a commit takes the index
    /// lock and runs the repository's hooks like plain Git. The child has no
    /// TTY: stdin is the message pipe.
    pub(crate) fn command(&self, dir: &Path, plan: &CommitPlan) -> Result<Command, PlanError> {
        let mut command = Command::new(&self.program);
        command
            .args(self.argv(dir, plan)?)
            .env("GIT_TERMINAL_PROMPT", "0");
        remove_repository_environment(&mut command);
        Ok(command)
    }

    /// Runs the commit, delivering hook and Git output to `on_output` as it
    /// arrives. `cancel` stops the whole process tree; see
    /// [`CommitStatus::Cancelled`]. There is no time limit.
    pub fn commit(
        &self,
        dir: &Path,
        plan: &CommitPlan,
        cancel: &CancelToken,
        mut on_output: impl FnMut(OutputChunk),
    ) -> Result<CommitOutcome, CommitError> {
        // Git treats an empty -C as a no-op, silently selecting the process cwd.
        if dir.as_os_str().is_empty() {
            let error = io::Error::new(io::ErrorKind::InvalidInput, "Git directory is empty");
            return Err(CommitError::Git(error.into()));
        }
        let command = self.command(dir, plan).map_err(CommitError::Plan)?;
        let input = plan
            .final_message()
            .map_err(CommitError::Plan)?
            .into_bytes();
        let tip_tree = match plan.mode {
            CommitMode::Reword => Some(self.rev_parse(dir, "HEAD^{tree}")?),
            _ => None,
        };
        let (exit, output, cancel_incomplete) = stream::run(
            command,
            input,
            cancel,
            self.retained_limit,
            &self.kill_program,
            &mut on_output,
        )
        .map_err(CommitError::Git)?;
        let mut status = match exit {
            Exit::Cancelled => CommitStatus::Cancelled,
            Exit::CancelIncomplete => CommitStatus::CancelIncomplete,
            Exit::Exited(status) if status.success() => CommitStatus::Committed,
            Exit::Exited(status) => CommitStatus::Failed {
                code: status.code(),
            },
        };
        // A hook can edit and stage files, changing what `--amend --only` records.
        // The commit exists whatever the check finds: a failed read never turns
        // it into an error, it is reported as `tree_check_failed`.
        let mut tree_check_failed = false;
        if let Some(before) = tip_tree.filter(|_| status == CommitStatus::Committed) {
            let changed = self.rev_parse(dir, "HEAD^{tree}").and_then(|after| {
                if after == before {
                    return Ok(None);
                }
                self.rev_parse(dir, "HEAD").map(Some)
            });
            match changed {
                Ok(Some(new_head)) => status = CommitStatus::RewordChangedTree { new_head },
                Ok(None) => {}
                Err(_) => tree_check_failed = true,
            }
        }
        Ok(CommitOutcome {
            status,
            output,
            cancel_incomplete,
            tree_check_failed,
        })
    }

    fn rev_parse(&self, dir: &Path, rev: &str) -> Result<String, CommitError> {
        let mut command = Command::new(&self.program);
        command.arg("-C").arg(dir).args(["rev-parse", rev]);
        remove_repository_environment(&mut command);
        let output = command
            .output()
            .map_err(|error| CommitError::Git(stream::spawn_error(error, &self.program)))?;
        if !output.status.success() {
            return Err(CommitError::Git(GitError::CommandFailed {
                code: output.status.code(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            }));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }
}

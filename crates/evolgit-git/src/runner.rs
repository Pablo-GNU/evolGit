//! Read-only Git CLI access for the local inspection slice (S4).
//!
//! Commands use an argument array, never a shell:
//!
//! `git -c core.quotePath=false -c color.ui=false -c core.fsmonitor=false
//! --no-pager -C <dir> --no-optional-locks <typed operation>`.
//!
//! Trust model: the runner follows Git's own. Filter drivers the user
//! configured (for example Git LFS) run as they do for the Git CLI, because a
//! filter can only be defined in Git configuration, never in tracked files.
//! Git's ownership check (`safe.directory`) is kept and surfaces as
//! [`GitError::DubiousOwnership`]. Status runs no hooks, `core.fsmonitor` is
//! disabled, optional locks are off so status won't rewrite the index, and lazy
//! fetching is disabled with `GIT_NO_LAZY_FETCH` (Git 2.44 or newer; older Git
//! ignores it). Inherited `GIT_CONFIG_*` variables and user config (including
//! `safe.directory`) pass through unchanged, exactly as for plain Git.
//! Output remains byte-oriented.

mod commit_context;
pub mod diff;
mod discard;
pub(crate) mod process;
mod stage;
#[cfg(test)]
mod tests;

pub use commit_context::{GitIdentity, GpgFormat, Ident, SigningConfig, TipCommit};
pub use discard::DiscardAction;
pub use stage::StageDirection;

use std::{
    fmt, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

/// Minimum supported Git version: 2.36 added `worktree list --porcelain -z`.
pub const MIN_GIT_VERSION: (u32, u32, u32) = (2, 36, 0);
const PATH_FORMAT_VERSION: (u32, u32, u32) = (2, 31, 0);
const STDERR_LIMIT: usize = 8 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    /// The version line, including any vendor suffix, without its line ending.
    pub raw: String,
}

impl GitVersion {
    fn numbers(&self) -> (u32, u32, u32) {
        (self.major, self.minor, self.patch)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitCapabilities {
    pub version: GitVersion,
    pub supports_path_format_absolute: bool,
    pub supports_worktree_list_z: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum GitError {
    GitNotFound {
        program: PathBuf,
    },
    NotExecutable {
        program: PathBuf,
    },
    GitTooOld {
        found: GitVersion,
        required: (u32, u32, u32),
    },
    UnparsableVersion {
        raw: String,
    },
    Timeout {
        after: Duration,
    },
    OutputTooLarge {
        limit: usize,
    },
    NotARepository {
        dir: PathBuf,
    },
    DubiousOwnership {
        dir: PathBuf,
    },
    CommandFailed {
        code: Option<i32>,
        stderr: String,
    },
    MissingObjects {
        stderr: String,
    },
    Io {
        kind: io::ErrorKind,
        message: String,
    },
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GitNotFound { program } => write!(f, "Git not found: {}", program.display()),
            Self::NotExecutable { program } => write!(f, "Cannot execute {}", program.display()),
            Self::GitTooOld {
                found,
                required: (major, minor, patch),
            } => write!(
                f,
                "Git {major}.{minor}.{patch} or newer is required; found {}",
                found.raw
            ),
            Self::UnparsableVersion { raw } => write!(f, "Unrecognized Git version: {raw:?}"),
            Self::Timeout { after } => write!(f, "Git timed out after {after:?}"),
            Self::OutputTooLarge { limit } => write!(f, "Git output exceeded {limit} bytes"),
            Self::NotARepository { dir } => write!(f, "Not a Git repository: {}", dir.display()),
            Self::DubiousOwnership { dir } => {
                write!(f, "Git rejected the ownership of {}", dir.display())
            }
            Self::CommandFailed { code, stderr } => match code {
                Some(code) => write!(f, "Git exited with code {code}: {stderr}"),
                None => write!(f, "Git terminated without an exit code: {stderr}"),
            },
            Self::MissingObjects { .. } => {
                f.write_str("Git objects are missing locally; fetch them with Git first")
            }
            Self::Io { message, .. } => write!(f, "Git I/O error: {message}"),
        }
    }
}

impl std::error::Error for GitError {}

impl From<io::Error> for GitError {
    fn from(error: io::Error) -> Self {
        Self::Io {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevParseQuery {
    ShowToplevel,
    GitCommonDir,
    GitDir,
    IsBareRepository,
    IsInsideWorkTree,
}

/// A runner for typed Git inspection and index operations.
#[derive(Clone, Debug)]
pub struct GitRunner {
    program: PathBuf,
    timeout: Duration,
    max_output: usize,
    /// Parsed `git --version`, cached on first success and shared by clones.
    version: Arc<OnceLock<GitVersion>>,
}

impl Default for GitRunner {
    fn default() -> Self {
        Self {
            program: PathBuf::from("git"),
            timeout: Duration::from_secs(30),
            max_output: 64 * 1024 * 1024,
            version: Arc::default(),
        }
    }
}

impl GitRunner {
    /// Uses Git from PATH, a 30-second timeout, and a 64 MiB combined output cap.
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the trusted Git executable for embedding or testing. Not exposed through IPC.
    pub fn with_program(mut self, program: PathBuf) -> Self {
        self.program = program;
        self.version = Arc::default();
        self
    }

    /// The Git executable this runner runs, so a commit uses the same Git as the reads.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Sets the time limit for each Git invocation.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets the combined byte limit for stdout and stderr per invocation.
    pub fn with_max_output(mut self, limit: usize) -> Self {
        self.max_output = limit;
        self
    }

    pub fn version(&self) -> Result<GitOutput, GitError> {
        self.execute(Path::new("."), &["--version"])
    }

    /// Lists worktrees. A failure in a repository whose HEAD tree is missing
    /// locally (for example a partial clone, where lazy fetching is disabled)
    /// maps to [`GitError::MissingObjects`].
    pub fn worktree_list(&self, repo_dir: impl AsRef<Path>) -> Result<GitOutput, GitError> {
        self.execute_probing_objects(
            repo_dir.as_ref(),
            &["worktree", "list", "--porcelain", "-z"],
        )
    }

    /// Reads the status of a worktree with one Git call.
    ///
    /// Git's trust model applies. Stale index entries make status rehash files
    /// through the clean/process filter drivers the user configured (for example
    /// Git LFS), exactly as `git status` does, so filtered files report
    /// correctly. Git's ownership check stays active: an untrusted repository
    /// is [`GitError::DubiousOwnership`]. Status runs no hooks, `core.fsmonitor`
    /// is disabled, and the index is not refreshed.
    ///
    /// Lazy-fetch protection (`GIT_NO_LAZY_FETCH`) **requires Git 2.44**; missing
    /// a failure while the HEAD tree is missing locally maps to
    /// [`GitError::MissingObjects`].
    pub fn status(&self, worktree_dir: impl AsRef<Path>) -> Result<GitOutput, GitError> {
        self.execute_probing_objects(
            worktree_dir.as_ref(),
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
            ],
        )
    }

    pub fn rev_parse(
        &self,
        repo_dir: impl AsRef<Path>,
        query: RevParseQuery,
    ) -> Result<GitOutput, GitError> {
        let dir = repo_dir.as_ref();
        let option = match query {
            RevParseQuery::ShowToplevel => "--show-toplevel",
            RevParseQuery::GitCommonDir => "--git-common-dir",
            RevParseQuery::GitDir => "--git-dir",
            RevParseQuery::IsBareRepository => "--is-bare-repository",
            RevParseQuery::IsInsideWorkTree => "--is-inside-work-tree",
        };
        // Git older than 2.31 echoes the unknown option as a revision; don't send it.
        if matches!(
            query,
            RevParseQuery::ShowToplevel | RevParseQuery::GitCommonDir | RevParseQuery::GitDir
        ) && parse_version(&self.version()?.stdout)?.numbers() >= PATH_FORMAT_VERSION
        {
            return self.execute(dir, &["rev-parse", "--path-format=absolute", option]);
        }
        // The fallback `--git-dir` can return `.git` relative to Git's -C
        // directory. Keep the absolute path used for checkout and lock checks.
        let option = if query == RevParseQuery::GitDir {
            "--absolute-git-dir"
        } else {
            option
        };
        self.execute(dir, &["rev-parse", option])
    }

    /// Reads the repository's `origin` URL, read-only, through the same argument
    /// array, environment and limits as every other read. Git exits 1 with no
    /// output when the remote names no URL; a caller reads that as "no origin".
    pub fn remote_origin_url(&self, repo_dir: impl AsRef<Path>) -> Result<GitOutput, GitError> {
        self.execute(repo_dir.as_ref(), &["config", "--get", "remote.origin.url"])
    }

    pub fn probe(&self) -> Result<GitCapabilities, GitError> {
        let version = parse_version(&self.version()?.stdout)?;
        let numbers = version.numbers();
        if numbers < MIN_GIT_VERSION {
            return Err(GitError::GitTooOld {
                found: version,
                required: MIN_GIT_VERSION,
            });
        }
        Ok(GitCapabilities {
            version,
            supports_path_format_absolute: numbers >= PATH_FORMAT_VERSION,
            supports_worktree_list_z: numbers >= MIN_GIT_VERSION,
        })
    }

    /// Runs `args`; when Git fails, checks (never from its stderr text, which
    /// echoes user-controlled names) whether HEAD resolves while its tree is
    /// absent locally. Only then is the failure [`GitError::MissingObjects`],
    /// carrying the original stderr; every other outcome returns the original
    /// error. The probe shares the time the call has left.
    fn execute_probing_objects(&self, dir: &Path, args: &[&str]) -> Result<GitOutput, GitError> {
        let start = Instant::now();
        let error = match self.execute(dir, args) {
            Err(error @ GitError::CommandFailed { .. }) => error,
            result => return result,
        };
        if !self.supports_no_lazy_fetch(start) {
            return Err(error);
        }
        // Some(exited zero); None when skipped, timed out, killed by a signal, or Git could not run.
        let probe = |args: &[&str]| {
            let remaining = self.timeout.checked_sub(start.elapsed())?;
            match self.execute_within(dir, args, remaining) {
                Ok(_) => Some(true),
                Err(GitError::CommandFailed { code: Some(_), .. }) => Some(false),
                Err(_) => None,
            }
        };
        let tree_is_missing = probe(&["rev-parse", "--verify", "--quiet", "HEAD"]) == Some(true)
            && probe(&["cat-file", "-e", "HEAD^{tree}"]) == Some(false);
        match error {
            GitError::CommandFailed { stderr, .. } if tree_is_missing => {
                Err(GitError::MissingObjects { stderr })
            }
            error => Err(error),
        }
    }

    /// Whether Git is known to be 2.44+ (`GIT_NO_LAZY_FETCH`); unknown counts as no.
    fn supports_no_lazy_fetch(&self, start: Instant) -> bool {
        if self.version.get().is_none() {
            let left = self.timeout.saturating_sub(start.elapsed());
            let output = self.execute_within(Path::new("."), &["--version"], left);
            if let Ok(version) = output.and_then(|output| parse_version(&output.stdout)) {
                let _ = self.version.set(version);
            }
        }
        self.version
            .get()
            .is_some_and(|v| v.numbers() >= (2, 44, 0))
    }

    fn execute(&self, dir: &Path, args: &[&str]) -> Result<GitOutput, GitError> {
        self.execute_within(dir, args, self.timeout)
    }

    fn execute_within(
        &self,
        dir: &Path,
        args: &[&str],
        timeout: Duration,
    ) -> Result<GitOutput, GitError> {
        Self::execute_command(dir, &mut self.command(dir, args), timeout, self.max_output)
    }

    fn execute_command(
        dir: &Path,
        command: &mut Command,
        timeout: Duration,
        max_output: usize,
    ) -> Result<GitOutput, GitError> {
        Self::execute_command_with_input(dir, command, timeout, max_output, None)
    }

    fn execute_command_with_input(
        dir: &Path,
        command: &mut Command,
        timeout: Duration,
        max_output: usize,
        input: Option<Vec<u8>>,
    ) -> Result<GitOutput, GitError> {
        // Git treats an empty -C as a no-op, silently selecting the process cwd.
        if dir.as_os_str().is_empty() {
            return Err(
                io::Error::new(io::ErrorKind::InvalidInput, "Git directory is empty").into(),
            );
        }

        let (status, output) = match input {
            Some(input) => process::run_with_input(command, timeout, max_output, Some(input))?,
            None => process::run(command, timeout, max_output)?,
        };
        if status.success() {
            return Ok(output);
        }

        let code = status.code();
        let mut stderr =
            String::from_utf8_lossy(&output.stderr[..output.stderr.len().min(STDERR_LIMIT)])
                .into_owned();
        if code == Some(128) {
            let fatal = stderr.lines().find(|line| line.starts_with("fatal: "));
            if let Some(message) = fatal {
                if message.starts_with("fatal: not a git repository") {
                    return Err(GitError::NotARepository { dir: dir.into() });
                }
                if message.starts_with("fatal: detected dubious ownership") {
                    return Err(GitError::DubiousOwnership { dir: dir.into() });
                }
            }
        }
        let mut end = stderr.len().min(STDERR_LIMIT);
        while !stderr.is_char_boundary(end) {
            end -= 1;
        }
        stderr.truncate(end);
        Err(GitError::CommandFailed { code, stderr })
    }

    pub(crate) fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args([
                "-c",
                "core.quotePath=false",
                "-c",
                "color.ui=false",
                "-c",
                "core.fsmonitor=false",
                "--no-pager",
                "-C",
            ])
            .arg(dir)
            .arg("--no-optional-locks")
            .args(args)
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        remove_repository_environment(&mut command);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW prevents a console flash in the desktop app. Unverified on Windows.
            command.creation_flags(0x0800_0000);
        }
        command
    }
}

/// Removes the variables that would redirect Git to another repository, index
/// or pager. Shared by the read-only runner and the commit write path (D2).
pub(crate) fn remove_repository_environment(command: &mut Command) {
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_NAMESPACE",
        "GIT_PAGER",
    ] {
        command.env_remove(key);
    }
}

fn parse_version(bytes: &[u8]) -> Result<GitVersion, GitError> {
    fn components(raw: &str) -> Option<(u32, u32, u32)> {
        let mut parts = raw.strip_prefix("git version ")?.splitn(3, '.');
        let number = |part: &str| {
            if part.bytes().all(|byte| byte.is_ascii_digit()) {
                part.parse().ok()
            } else {
                None
            }
        };
        let major = number(parts.next()?)?;
        let minor = number(parts.next()?)?;
        let patch = number(parts.next()?.split(|c: char| !c.is_ascii_digit()).next()?)?;
        Some((major, minor, patch))
    }

    let text = String::from_utf8_lossy(bytes);
    let raw = text.trim_end_matches(['\r', '\n']).to_owned();
    let Some((major, minor, patch)) = components(&raw) else {
        return Err(GitError::UnparsableVersion { raw });
    };
    Ok(GitVersion {
        major,
        minor,
        patch,
        raw,
    })
}

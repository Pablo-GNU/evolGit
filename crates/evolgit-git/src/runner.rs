//! Read-only Git CLI access for the local inspection slice (S4).
//!
//! Commands use an argument array, never a shell:
//!
//! `git -c core.quotePath=false -c color.ui=false -c core.fsmonitor=false
//! --no-pager -C <dir> --no-optional-locks <typed operation>`.
//!
//! Only fixed read-only operations are exposed. Optional locks are disabled so
//! status won't rewrite the index; fsmonitor hooks and clean filters are disabled.
//! `GIT_NO_LAZY_FETCH` blocks partial-clone fetches; Git before 2.44 ignores it.
//! Per-command config overrides (see [`GitRunner::status`]) travel in the
//! `GIT_CONFIG_COUNT`/`GIT_CONFIG_KEY_<n>`/`GIT_CONFIG_VALUE_<n>` environment
//! variables, which Git before 2.31 ignores. Repository overrides and any
//! inherited `GIT_CONFIG_COUNT`/`KEY_*`/`VALUE_*` are removed from the
//! environment, but user config (including `safe.directory`) is retained.
//! Output remains byte-oriented.

mod process;
#[cfg(test)]
mod tests;

use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    fmt, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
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
    IsBareRepository,
    IsInsideWorkTree,
}

/// A runner for the fixed set of read-only Git operations in this slice.
#[derive(Clone, Debug)]
pub struct GitRunner {
    program: PathBuf,
    timeout: Duration,
    max_output: usize,
}

impl Default for GitRunner {
    fn default() -> Self {
        Self {
            program: PathBuf::from("git"),
            timeout: Duration::from_secs(30),
            max_output: 64 * 1024 * 1024,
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
        self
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

    /// Lists worktrees. A repository with missing local objects (for example a
    /// partial clone, where lazy fetching is disabled) maps to [`GitError::MissingObjects`].
    pub fn worktree_list(&self, repo_dir: impl AsRef<Path>) -> Result<GitOutput, GitError> {
        self.execute(
            repo_dir.as_ref(),
            &["worktree", "list", "--porcelain", "-z"],
        )
        .map_err(missing_objects)
    }

    /// Reads the status of a worktree without running repository-configured programs.
    ///
    /// Stale index entries make status rehash files through their clean/process
    /// filter drivers, which are programs. First `git config` lists every driver
    /// that configures `clean` or `process`; then status runs with, for each
    /// driver, `filter.<name>.clean`, `.process` and `.required` overridden to
    /// empty, empty and `false` (a blanked but `required` filter would make Git
    /// abort). The overrides use `GIT_CONFIG_COUNT`/`GIT_CONFIG_KEY_<n>`/
    /// `GIT_CONFIG_VALUE_<n>`, which carry any key verbatim (`=` or spaces in a
    /// driver name need no escaping). **Requires Git 2.31 or newer**; older Git
    /// ignores them and would run the filters. Records whose key cannot be
    /// parsed as `filter.<name>.clean|process` are skipped.
    ///
    /// Lazy-fetch protection (`GIT_NO_LAZY_FETCH`) **requires Git 2.44**; missing
    /// objects map to [`GitError::MissingObjects`].
    ///
    /// The config query and the status share one timeout budget: status gets
    /// only the time left after the query, and [`GitError::Timeout`] reports the
    /// whole budget.
    ///
    /// Status runs with `--ignore-submodules=dirty`, because the filters of a
    /// submodule's own repository are not queried here. Trade-off: a submodule
    /// with a changed commit still shows, but uncommitted or untracked content
    /// inside a submodule is not reported in this slice.
    pub fn status(&self, worktree_dir: impl AsRef<Path>) -> Result<GitOutput, GitError> {
        let dir = worktree_dir.as_ref();
        let start = Instant::now();
        let mut config = Vec::new();
        for name in self.filter_drivers(dir)? {
            for (variable, value) in [("clean", ""), ("process", ""), ("required", "false")] {
                let mut key = OsString::from("filter.");
                key.push(&name);
                key.push(format!(".{variable}"));
                config.push((key, OsString::from(value)));
            }
        }
        let remaining = self.timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Err(GitError::Timeout {
                after: self.timeout,
            });
        }
        let args = [
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
            "--ignore-submodules=dirty",
        ];
        self.execute_within(dir, &args, &config, remaining)
            .map_err(|error| match error {
                GitError::Timeout { .. } => GitError::Timeout {
                    after: self.timeout,
                },
                error => missing_objects(error),
            })
    }

    /// Names of the filter drivers that configure a clean or process command.
    fn filter_drivers(&self, dir: &Path) -> Result<BTreeSet<OsString>, GitError> {
        let pattern = r"^filter\..*\.(clean|process)$";
        let output = match self.execute(dir, &["config", "--null", "--get-regexp", pattern]) {
            Ok(output) => output,
            Err(GitError::CommandFailed { code: Some(1), .. }) => return Ok(BTreeSet::new()),
            Err(error) => return Err(error),
        };
        let mut names = BTreeSet::new();
        for record in output.stdout.split(|b| *b == 0) {
            // Records are `key\nvalue`; a key without a value has no newline. A
            // subsection cannot hold a newline, so the key ends at the first one.
            let end = record
                .iter()
                .position(|b| *b == b'\n')
                .unwrap_or(record.len());
            let name = record[..end]
                .strip_prefix(b"filter.")
                .and_then(|key| {
                    key.strip_suffix(b".clean")
                        .or_else(|| key.strip_suffix(b".process"))
                })
                .and_then(os_string);
            if let Some(name) = name {
                names.insert(name);
            }
        }
        Ok(names)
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
            RevParseQuery::IsBareRepository => "--is-bare-repository",
            RevParseQuery::IsInsideWorkTree => "--is-inside-work-tree",
        };
        // Git older than 2.31 echoes the unknown option as a revision; don't send it.
        if matches!(
            query,
            RevParseQuery::ShowToplevel | RevParseQuery::GitCommonDir
        ) && parse_version(&self.version()?.stdout)?.numbers() >= PATH_FORMAT_VERSION
        {
            return self.execute(dir, &["rev-parse", "--path-format=absolute", option]);
        }
        self.execute(dir, &["rev-parse", option])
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

    fn execute(&self, dir: &Path, args: &[&str]) -> Result<GitOutput, GitError> {
        self.execute_within(dir, args, &[], self.timeout)
    }

    fn execute_within(
        &self,
        dir: &Path,
        args: &[&str],
        config: &[(OsString, OsString)],
        timeout: Duration,
    ) -> Result<GitOutput, GitError> {
        // Git treats an empty -C as a no-op, silently selecting the process cwd.
        if dir.as_os_str().is_empty() {
            return Err(
                io::Error::new(io::ErrorKind::InvalidInput, "Git directory is empty").into(),
            );
        }

        let (status, output) = process::run(
            &mut self.command(dir, args, config),
            timeout,
            self.max_output,
        )?;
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

    /// Builds the command, passing `config` as `(key, value)` environment config.
    pub(crate) fn command(
        &self,
        dir: &Path,
        args: &[&str],
        config: &[(OsString, OsString)],
    ) -> Command {
        let inherited = env::vars_os().map(|(name, _)| name);
        self.command_with_inherited(dir, args, config, inherited)
    }

    /// `inherited` lists the environment variable names to scan for stale
    /// `GIT_CONFIG_COUNT`/`KEY_*`/`VALUE_*` entries. They are removed (case-insensitively,
    /// for Windows) so only the overrides given in `config` apply, numbered from 0.
    pub(crate) fn command_with_inherited(
        &self,
        dir: &Path,
        args: &[&str],
        config: &[(OsString, OsString)],
        inherited: impl IntoIterator<Item = OsString>,
    ) -> Command {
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
        for name in inherited {
            let upper = name.to_string_lossy().to_ascii_uppercase();
            if upper == "GIT_CONFIG_COUNT"
                || upper.starts_with("GIT_CONFIG_KEY_")
                || upper.starts_with("GIT_CONFIG_VALUE_")
            {
                command.env_remove(name);
            }
        }
        if !config.is_empty() {
            command.env("GIT_CONFIG_COUNT", config.len().to_string());
            for (index, (key, value)) in config.iter().enumerate() {
                command.env(format!("GIT_CONFIG_KEY_{index}"), key);
                command.env(format!("GIT_CONFIG_VALUE_{index}"), value);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW prevents a console flash in the desktop app. Unverified on Windows.
            command.creation_flags(0x0800_0000);
        }
        command
    }
}

/// Maps stderr that means "objects absent locally" (lazy fetching disabled, a
/// promisor remote, or Git 2.53's `bad tree object` in a treeless clone) from a
/// failed command to [`GitError::MissingObjects`]. Matches the C-locale text.
fn missing_objects(error: GitError) -> GitError {
    const PATTERNS: [&str; 3] = ["lazy fetching disabled", "promisor", "bad tree object"];
    match error {
        GitError::CommandFailed { stderr, .. }
            if PATTERNS.iter().any(|pattern| stderr.contains(pattern)) =>
        {
            GitError::MissingObjects { stderr }
        }
        error => error,
    }
}

/// Bytes to an environment-safe string; `None` where the platform cannot hold them.
fn os_string(bytes: &[u8]) -> Option<OsString> {
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        Some(OsStr::from_bytes(bytes).to_owned())
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(bytes).ok().map(OsString::from)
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

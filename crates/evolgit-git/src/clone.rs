//! Write path: `git clone`, separate from the read-only [`crate::GitRunner`] (D5).
//!
//! A clone is the first operation that creates files, so the destination is
//! decided and checked before Git runs, and what is left on disk afterwards is
//! described from the filesystem, never from Git's word. The whole invocation
//! is one argument array ([`CloneRunner::argv`]):
//!
//! `git -c color.ui=false -c credential.interactive=never --no-pager -C <parent> clone --progress -- <url> <folder>`
//!
//! Nothing is ever passed through a shell, and `--` ends the options so neither
//! the URL nor the folder name can be read as an option.
//!
//! ## The destination
//!
//! - The plan names a parent folder and one folder name inside it
//!   ([`ClonePlan`]); no other destination shape exists.
//! - The destination must be absent or an empty directory. Anything else is
//!   refused before anything runs ([`ClonePlanError::DestinationExists`]), so a
//!   clone never overwrites and never merges into an existing folder.
//! - A missing parent is created (`git -C` needs it), as the Clone dialog
//!   announces ("Parent folder is missing · It will be created."). A parent
//!   folder created here is left in place, even when the clone is stopped: it
//!   belongs to the path the user chose.
//! - Only Git creates the destination folder itself, so afterwards the outcome
//!   says what is on disk ([`DestinationAfter`]): the clone, nothing, a folder
//!   that was there before and stays empty, or the partial folder that could not
//!   be removed. Cleanup removes exactly one thing — the destination folder this
//!   clone created, or the entries inside a destination that existed empty
//!   before — and never touches anything that was there before.
//! - Cleanup runs after every outcome that is not a completed clone, so a failed
//!   or stopped clone leaves the destination as it was and "Try again" is
//!   possible instead of facing a non-empty folder.
//!
//! ## The child's environment
//!
//! - `GIT_TERMINAL_PROMPT=0`: a missing credential fails at once instead of
//!   waiting for a terminal nobody can answer ([`CloneFailure::Authentication`]).
//!   `credential.interactive=never` and `GCM_INTERACTIVE=never` disable Git
//!   Credential Manager prompts. Git for Windows' helper selector is bypassed
//!   for HTTP(S) clones when its config can be read, without changing the configured
//!   credential stores. If the probe fails, Git keeps its configured helpers.
//! - `LC_ALL=C`, `LANG=C`: the progress lines and the failure texts are parsed,
//!   so Git must print the English text. This is the one place where the crate
//!   overrides the caller's locale (the commit path keeps it, because nothing
//!   there reads Git's text).
//! - The variables that would point Git at another repository, index or pager
//!   are removed ([`crate::runner`]).
//!
//! ## Host keys
//!
//! Managed SSH clones use one resolved OpenSSH executable for their config probe
//! and for Git. Unknown keys require review; changed keys are never accepted.
//! If GIT_SSH_COMMAND, GIT_SSH or core.sshCommand is configured, only the user's
//! SSH command can decide trust. EvolGit does not inspect or write a different
//! store; trust must be established outside the app if that command rejects it.
//! Any listed conditional include target that sets core.sshCommand counts as
//! custom regardless of whether its condition will match after cloning.
//!
//! ## Progress and Stop
//!
//! Progress comes from Git itself (`--progress`, because stderr is not a TTY)
//! and is delivered as it arrives ([`CloneEvent`]): the raw output, capped like
//! the commit path ([`RetainedOutput`]), and the phases of [`ClonePhase`]. The
//! final outcome keeps the latest update per phase, so that log is bounded by
//! the five phase names, and the pending line buffer is bounded too
//! (`progress::MAX_PENDING`).
//!
//! Stop uses the crate's streaming runner ([`crate::stream`]): the child is in
//! its own process group on Unix and in a Job Object on Windows, and Cancel ends
//! the whole tree. What Cancel left behind is then removed and reported as above.
//!
//! ## What a result means
//!
//! [`CloneStatus::Cloned`] means Git exited zero: the destination holds the clone
//! it wrote. Nothing here calls that directory a repository; the app opens it
//! first (D5). Every other status means no clone: a partial directory is never
//! reported as one, and the failure kind says what Git refused or could not
//! reach.

#[cfg(any(windows, all(unix, test)))]
mod credentials;
mod progress;
#[cfg(test)]
mod tests;
mod trust;

use crate::{
    path::GitPath,
    runner::{self, remove_repository_environment, GitError},
    ssh::{
        self, Acceptance, AcceptedKey, HostKeyReport, HostKeyState, SshError, SshHostKeys,
        SshRemote,
    },
    stream::{self, CancelToken, Exit, OutputChunk, OutputStream, RetainedOutput},
};
use std::{
    ffi::{OsStr, OsString},
    fmt, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

/// How a clone source is reached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transport {
    Https,
    /// Plain `http`: unencrypted; the Clone dialog warns about it.
    Http,
    Git,
    Ssh,
    /// A `file://` URL.
    File,
    /// A local path.
    Path,
}

/// The source of a clone: the URL Git receives and what it means.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CloneSource {
    /// The URL as typed, trimmed of surrounding blanks: this exact text is the
    /// argument Git gets.
    pub url: String,
    pub transport: Transport,
    /// Set only for [`Transport::Ssh`], where a host key has to be checked.
    pub ssh: Option<SshRemote>,
}

impl CloneSource {
    /// Parses a source URL. The SSH forms are the ones [`SshRemote`] accepts
    /// (scp-like and `ssh://host:port`), so a clone and its host-key check
    /// cannot disagree about host or port.
    pub fn parse(url: &str) -> Result<Self, ClonePlanError> {
        let text = url.trim();
        if text.is_empty() {
            return Err(ClonePlanError::EmptySource);
        }
        if text.chars().any(char::is_control) {
            return Err(ClonePlanError::InvalidSource {
                url: text.into(),
                reason: "it contains a control character".into(),
            });
        }
        let ssh = match SshRemote::parse(text) {
            Ok(ssh) => ssh,
            Err(SshError::NotApplicable { .. }) => return local_source(text),
            Err(SshError::InvalidUrl { reason, .. }) => {
                return Err(ClonePlanError::InvalidSource {
                    url: text.into(),
                    reason,
                })
            }
            Err(error) => {
                return Err(ClonePlanError::InvalidSource {
                    url: text.into(),
                    reason: error.to_string(),
                })
            }
        };
        Ok(Self {
            url: text.into(),
            transport: Transport::Ssh,
            ssh: Some(ssh),
        })
    }
}

/// The non-SSH forms: a URL with a scheme this crate knows, or a local path.
fn local_source(text: &str) -> Result<CloneSource, ClonePlanError> {
    let transport = match scheme(text) {
        None => Transport::Path,
        Some(scheme) => match scheme.to_ascii_lowercase().as_str() {
            "https" => Transport::Https,
            "http" => Transport::Http,
            "git" => Transport::Git,
            "file" => Transport::File,
            other => {
                return Err(ClonePlanError::UnsupportedScheme {
                    url: text.into(),
                    scheme: other.into(),
                })
            }
        },
    };
    Ok(CloneSource {
        url: text.into(),
        transport,
        ssh: None,
    })
}

/// The scheme of a URL, without `://`. A single letter is a Windows drive
/// letter (`C://repo`), not a scheme.
fn scheme(text: &str) -> Option<&str> {
    let (scheme, _) = text.split_once("://")?;
    (scheme.len() > 1).then_some(scheme)
}

/// A clone to run: where it reads from and exactly where it writes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClonePlan {
    pub source: CloneSource,
    /// The folder the clone is created in; it is created when missing.
    pub parent: PathBuf,
    /// The name of the one folder Git creates; a single path component.
    pub folder: String,
}

impl ClonePlan {
    /// Builds a plan, refusing a source or folder name that cannot be used.
    /// The destination itself is checked when the clone runs
    /// ([`CloneRunner::clone`]), because it is filesystem state.
    pub fn new(
        source: impl AsRef<str>,
        parent: impl Into<PathBuf>,
        folder: impl Into<String>,
    ) -> Result<Self, ClonePlanError> {
        let plan = Self {
            source: CloneSource::parse(source.as_ref())?,
            parent: parent.into(),
            folder: folder.into(),
        };
        if plan.parent.as_os_str().is_empty() {
            return Err(ClonePlanError::EmptyParent);
        }
        validate_folder(&plan.folder)?;
        Ok(plan)
    }

    /// `parent/folder`: the path Git writes into and the outcome reports.
    pub fn destination(&self) -> PathBuf {
        self.parent.join(&self.folder)
    }
}

/// Names Windows reserves for devices, at any extension.
#[cfg(windows)]
const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// A folder name is one plain name: never a path, never a device name on
/// Windows. The Windows rules are applied by the Windows build only, because a
/// destination inside a distribution on another filesystem is reached through
/// that environment (T8) and its rules differ.
fn validate_folder(folder: &str) -> Result<(), ClonePlanError> {
    let invalid = |reason: &'static str| {
        Err(ClonePlanError::InvalidFolder {
            folder: folder.to_owned(),
            reason,
        })
    };
    if folder.is_empty() {
        return invalid("it is empty");
    }
    if folder == "." || folder == ".." {
        return invalid("it is a relative path, not a name");
    }
    if folder.contains(['/', '\\']) {
        return invalid("it contains a path separator");
    }
    if folder.chars().any(char::is_control) {
        return invalid("it contains a control character");
    }
    #[cfg(windows)]
    {
        if folder.ends_with(['.', ' ']) {
            return invalid("it ends with a dot or a space");
        }
        if folder.contains(['<', '>', ':', '"', '|', '?', '*']) {
            return invalid("it contains a character Windows does not allow in a name");
        }
        let reserved = folder
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        if RESERVED_NAMES.contains(&reserved.as_str()) {
            return invalid("it is a name Windows reserves for a device");
        }
    }
    Ok(())
}

/// Why a clone cannot be planned or must not be attempted.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ClonePlanError {
    /// The source URL is empty.
    EmptySource,
    /// The source URL cannot be used, for the stated reason.
    InvalidSource { url: String, reason: String },
    /// The URL's scheme is not one a clone supports.
    UnsupportedScheme { url: String, scheme: String },
    /// The folder is not one plain name.
    InvalidFolder {
        folder: String,
        reason: &'static str,
    },
    /// The parent folder path is empty.
    EmptyParent,
    /// Something is at the destination and it is not an empty directory.
    /// Nothing was run and nothing was overwritten.
    DestinationExists { path: PathBuf },
}

impl fmt::Display for ClonePlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySource => f.write_str("The source URL is empty"),
            Self::InvalidSource { url, reason } => {
                write!(f, "Cannot clone from {url:?}: {reason}")
            }
            Self::UnsupportedScheme { url, scheme } => {
                write!(f, "{url:?} uses {scheme}, which a clone does not support")
            }
            Self::InvalidFolder { folder, reason } => {
                write!(f, "{folder:?} is not a usable folder name: {reason}")
            }
            Self::EmptyParent => f.write_str("The destination parent folder is empty"),
            Self::DestinationExists { path } => write!(
                f,
                "{} already exists and is not an empty directory",
                path.display()
            ),
        }
    }
}

impl std::error::Error for ClonePlanError {}

/// The phases the Clone dialog shows, in the order Git runs them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClonePhase {
    Counting,
    Compressing,
    Receiving,
    ResolvingDeltas,
    UpdatingFiles,
}

/// One progress update of one phase.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhaseUpdate {
    pub phase: ClonePhase,
    /// The percentage Git printed, 0 to 100.
    pub percent: u8,
    /// The `done` and `total` counts Git printed in parentheses, when it did.
    pub items: Option<(u64, u64)>,
}

/// Something that happened during the clone, delivered while Git runs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CloneEvent {
    /// Child output, in arrival order per stream.
    Output(OutputChunk),
    /// A progress phase advanced.
    Phase(PhaseUpdate),
}

/// Why Git did not finish a clone, from what it printed. Every kind is stable
/// for the IPC layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum CloneFailure {
    /// A credential is missing or refused, or could not be asked for.
    Authentication,
    /// The remote could not be reached.
    Network,
    /// The remote has no such repository.
    NotFound,
    /// Git refused: the destination exists and is not empty (a race with the
    /// check that ran before the clone).
    DestinationExists,
    /// The host key is unknown or differs, as Git sees it.
    HostKey,
    /// The user's SSH command refused the host key; only it manages trust.
    ExternalHostTrust,
    /// Git failed for another reason; its output is in the outcome.
    Other,
}

impl CloneFailure {
    /// The stable name of this failure, for the IPC layer.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Authentication => "authentication",
            Self::Network => "network",
            Self::NotFound => "not_found",
            Self::DestinationExists => "destination_exists",
            Self::HostKey => "host_key",
            Self::ExternalHostTrust => "external_host_trust",
            Self::Other => "other",
        }
    }
}

/// How the clone ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CloneStatus {
    /// Git exited zero: the destination holds the clone it wrote. Nothing here
    /// calls that a repository before the app opens it.
    Cloned,
    /// Git ran and refused or failed; the destination was left as it was.
    Failed {
        failure: CloneFailure,
        code: Option<i32>,
    },
    /// Stop ended the process tree; the destination was left as it was.
    Cancelled,
    /// Stop left part of Git's process tree alive. The destination was still
    /// returned to how it was, but the surviving processes may still write.
    CancelIncomplete,
    /// Nothing ran: the destination environment does not know the host key of
    /// the SSH source. The report carries what a confirmation screen shows.
    HostKeyRequired { report: HostKeyReport },
    /// Nothing ran: the environment knows a different key for that host. It is
    /// never accepted from here.
    HostKeyChanged { report: HostKeyReport },
}

/// What is at the destination once the clone ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DestinationAfter {
    /// Nothing is there: it was absent and is removed, or was never created.
    Nothing,
    /// An empty directory is there: the destination existed empty before and was
    /// kept, emptied of the partial clone.
    EmptyDirectory,
    /// Removing what the clone created failed. The folder is left at the
    /// destination either way (`entries` is how many top-level entries remain
    /// inside it, so it can be 0 when only the folder itself could not be
    /// removed) and `cleanup_error` says why.
    Partial {
        entries: usize,
        cleanup_error: String,
    },
    /// Git finished: the destination holds the clone it wrote.
    Cloned,
}

/// The result of one clone, with the inputs it ran with.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CloneOutcome {
    /// The plan as it was run: a failure never loses the URL or the destination.
    pub plan: ClonePlan,
    pub status: CloneStatus,
    /// `plan.destination()`, kept separately because it is the path the outcome
    /// and any leftover message name.
    pub destination: PathBuf,
    /// What is on disk at the destination now.
    pub disk: DestinationAfter,
    /// The latest update of each phase, in the order the phases first appeared.
    /// Bounded by the number of phase names.
    pub phases: Vec<PhaseUpdate>,
    /// The tail of Git's output, capped.
    pub output: RetainedOutput,
    /// Stop was requested but part of Git's process tree is still alive.
    pub cancel_incomplete: bool,
}

/// A clone that could not be attempted or started. A clone that ran and failed
/// is a [`CloneOutcome`] with [`CloneStatus::Failed`]: its output and inputs
/// matter, so it is not an error.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum CloneError {
    /// The plan cannot be executed. Nothing ran and nothing was written.
    Plan(ClonePlanError),
    /// The destination could not be read or its parent could not be created.
    /// Nothing was cloned.
    Destination {
        path: PathBuf,
        kind: io::ErrorKind,
        message: String,
    },
    /// The host key could not be inspected, so the clone did not start.
    Ssh(SshError),
    /// Git could not be started or its output could not be read.
    Git(GitError),
}

impl fmt::Display for CloneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plan(error) => error.fmt(f),
            Self::Destination {
                path,
                kind,
                message,
            } => write!(
                f,
                "Cannot use the destination {} ({kind:?}): {message}",
                path.display()
            ),
            Self::Ssh(error) => error.fmt(f),
            Self::Git(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for CloneError {}

/// The destination as it was before Git ran.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Before {
    /// Nothing was there: Git creates the folder, and cleanup removes it.
    Absent,
    /// An empty directory was there: Git fills it, and cleanup keeps it.
    Empty,
}

/// Runs `git clone` for a [`ClonePlan`].
#[derive(Clone, Debug)]
pub struct CloneRunner {
    program: PathBuf,
    retained_limit: usize,
    kill_program: PathBuf,
    host_keys: SshHostKeys,
    trust: Arc<trust::Reviews>,
}

impl Default for CloneRunner {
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
            host_keys: SshHostKeys::new(),
            trust: Arc::default(),
        }
    }
}

impl CloneRunner {
    /// Uses Git from PATH, the environment's OpenSSH tools and keeps the last
    /// 256 KiB of each output stream.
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

    /// Overrides the host-key inspector, for embedding or testing. Not exposed
    /// through IPC.
    pub fn with_host_keys(mut self, host_keys: SshHostKeys) -> Self {
        self.host_keys = host_keys;
        self.trust = Arc::default();
        self
    }

    /// The full argument array, without the program.
    pub fn argv(&self, plan: &ClonePlan) -> Vec<OsString> {
        let mut argv: Vec<OsString> = [
            "-c",
            "color.ui=false",
            "-c",
            "credential.interactive=never",
            "--no-pager",
            "-C",
        ]
        .map(OsString::from)
        .into();
        argv.push(plan.parent.clone().into());
        argv.extend(["clone", "--progress", "--"].map(OsString::from));
        argv.push(plan.source.url.clone().into());
        argv.push(plan.folder.clone().into());
        argv
    }

    /// The environment is shared by the clone and its Git config probes.
    fn git(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never");
        remove_repository_environment(&mut command);
        command
    }

    fn config_probe(
        &self,
        parent: &Path,
        git_dir: Option<&Path>,
        args: &[&OsStr],
        failed: impl FnOnce(Option<i32>) -> CloneError,
    ) -> Result<Vec<u8>, CloneError> {
        let mut command = self.git();
        command.arg("-C").arg(existing_parent(parent));
        if let Some(git_dir) = git_dir {
            command.arg("--git-dir").arg(git_dir);
        }
        command
            .arg("config")
            .args(args)
            // git config (unlike git clone) honours this deprecated override.
            .env_remove("GIT_CONFIG")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let (status, output) =
            runner::process::run(&mut command, Duration::from_secs(5), 64 * 1024)
                .map_err(CloneError::Git)?;
        match status.code() {
            Some(0) => Ok(output.stdout),
            Some(1) if output.stderr.is_empty() && output.stdout.is_empty() => Ok(Vec::new()),
            code => Err(failed(code)),
        }
    }

    fn has_custom_ssh(
        &self,
        parent: &Path,
        destination: Option<&Path>,
    ) -> Result<bool, CloneError> {
        if custom_ssh_environment() {
            return Ok(true);
        }
        // Do not discover some other repository around the clone's parent.
        // Git needs the probe path's immediate parent to exist to evaluate
        // includeIf.gitdir. Point it at the first missing path that clone
        // will create, without creating anything to probe it.
        let git_dir = if let Some(destination) = destination {
            let path = std::path::absolute(destination.join(".git"))
                .map_err(|error| CloneError::Ssh(error.into()))?;
            Some(
                path.ancestors()
                    .find(|path| path.parent().is_some_and(Path::is_dir))
                    .ok_or(CloneError::Ssh(SshError::ReviewStale))?
                    .to_path_buf(),
            )
        } else {
            // With no review, check the process's Git configuration only to
            // explain the refusal; there is no clone destination to probe.
            None
        };
        let probe = |args: &[&OsStr]| {
            self.config_probe(parent, git_dir.as_deref(), args, |code| {
                CloneError::Ssh(SshError::ToolFailed {
                    tool: "git config".into(),
                    code,
                    stderr: "Could not determine whether Git uses a custom SSH command".into(),
                })
            })
        };
        let get_ssh = ["--get", "core.sshCommand"].map(OsStr::new);
        if !probe(&get_ssh)?.is_empty() {
            return Ok(true);
        }
        let format = ["--null", "--show-origin", "--type=path"].map(OsStr::new);
        let filter = ["--get-regexp", r"^includeif\..*\.path$"].map(OsStr::new);
        let included = probe(&[format.as_slice(), &filter].concat())?;
        let invalid =
            || CloneError::Ssh(io::Error::other("Invalid Git config include path").into());
        let path = |bytes: &[u8]| {
            GitPath::from(bytes.to_vec())
                .to_path_buf()
                .map_err(|_| invalid())
        };
        if included.is_empty() {
            return Ok(false);
        }
        let mut fields = included
            .strip_suffix(&[0])
            .ok_or_else(invalid)?
            .split(|byte| *byte == 0);
        while let Some(origin) = fields.next() {
            let entry = fields.next().ok_or_else(invalid)?;
            let mut setting = entry.splitn(2, |byte| *byte == b'\n');
            let value = setting.nth(1).ok_or_else(invalid)?;
            let mut target = path(value)?;
            if target.is_relative() {
                let origin = path(origin.strip_prefix(b"file:").ok_or_else(invalid)?)?;
                target = existing_parent(parent).join(origin).with_file_name(target);
            }
            if !target.is_file() || fs::File::open(&target).is_err() {
                continue;
            }
            let file = ["--includes".as_ref(), "--file".as_ref(), target.as_os_str()];
            if !probe(&[file.as_slice(), &get_ssh].concat())?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Accept only a reviewed key in the same store. A custom Git SSH command
    /// owns its trust decisions; we never write to a guessed store for it.
    pub fn accept_host_key(
        &self,
        remote: &SshRemote,
        key: &AcceptedKey,
    ) -> Result<Acceptance, SshError> {
        if custom_ssh_environment() {
            return Err(SshError::ExternalTrustRequired);
        }
        let review = self.trust.snapshot(remote, key)?;
        let (parent, destination) = if let Some((review, _)) = &review {
            Self::destination_before(&review.destination).map_err(|_| SshError::ReviewStale)?;
            (review.parent.as_path(), Some(review.destination.as_path()))
        } else {
            (Path::new("."), None)
        };
        if self
            .has_custom_ssh(parent, destination)
            .map_err(|_| SshError::GitSshConfigUnreadable)?
        {
            return Err(SshError::ExternalTrustRequired);
        }
        let (review, used) = review.ok_or(SshError::ReviewStale)?;
        let config = self.host_keys.clone_config(
            &review.remote,
            review.explicit_port,
            existing_parent(&review.parent),
        )?;
        if config != review.config {
            return Err(SshError::ReviewStale);
        }
        let pending = self.host_keys.prepare_acceptance(&config, key, !used)?;
        self.trust.finish(remote, &review, used, pending)
    }

    /// Runs the clone, delivering output and phases to `on_event` as they
    /// arrive. `cancel` stops the whole process tree (see [`CloneStatus`]).
    /// There is no time limit.
    pub fn clone(
        &self,
        plan: &ClonePlan,
        cancel: &CancelToken,
        mut on_event: impl FnMut(CloneEvent),
    ) -> Result<CloneOutcome, CloneError> {
        if let Some(remote) = &plan.source.ssh {
            remote
                .validate_user(&plan.source.url)
                .map_err(CloneError::Ssh)?;
        }
        let destination = plan.destination();
        let before = Self::destination_before(&destination)?;
        let mut command = self.git();
        #[cfg(any(windows, all(unix, test)))]
        if matches!(plan.source.transport, Transport::Http | Transport::Https) {
            // The probe leaves the command untouched unless it can replay the helpers.
            let _ = credentials::bypass_selector(self, plan, &destination, &mut command);
        }
        command.args(self.argv(plan));
        let mut custom_ssh = false;
        // The host key comes first on the managed path: nothing is created for
        // a host this environment has never trusted.
        if let Some(remote) = &plan.source.ssh {
            custom_ssh = self.has_custom_ssh(&plan.parent, Some(&destination))?;
            if !custom_ssh {
                let ssh_command = self.host_keys.clone_command().map_err(CloneError::Ssh)?;
                let explicit_port = ssh::explicit_port(&plan.source.url);
                let config = self
                    .host_keys
                    .clone_config(remote, explicit_port, existing_parent(&plan.parent))
                    .map_err(CloneError::Ssh)?;
                let report = self
                    .host_keys
                    .inspect_config(remote, &config)
                    .map_err(CloneError::Ssh)?;
                if report.state != HostKeyState::Known {
                    self.trust.record(
                        &report,
                        trust::Context {
                            parent: plan.parent.clone(),
                            destination: destination.clone(),
                            remote: remote.clone(),
                            explicit_port,
                            config,
                        },
                    );
                    let status = if report.state == HostKeyState::Changed {
                        CloneStatus::HostKeyChanged { report }
                    } else {
                        CloneStatus::HostKeyRequired { report }
                    };
                    return Ok(CloneOutcome {
                        plan: plan.clone(),
                        status,
                        destination,
                        disk: match before {
                            Before::Absent => DestinationAfter::Nothing,
                            Before::Empty => DestinationAfter::EmptyDirectory,
                        },
                        phases: Vec::new(),
                        output: RetainedOutput::default(),
                        cancel_incomplete: false,
                    });
                }
                command
                    .env("GIT_SSH_COMMAND", ssh_command)
                    .env("GIT_SSH_VARIANT", "ssh");
            }
        }
        fs::create_dir_all(&plan.parent).map_err(|error| CloneError::Destination {
            path: plan.parent.clone(),
            kind: error.kind(),
            message: error.to_string(),
        })?;

        let mut parser = progress::Parser::new();
        let mut log = PhaseLog::default();
        let (exit, output, cancel_incomplete) = stream::run(
            command,
            Vec::new(),
            cancel,
            self.retained_limit,
            &self.kill_program,
            &mut |chunk: OutputChunk| {
                if chunk.stream == OutputStream::Stderr {
                    for update in parser.feed(&chunk.bytes) {
                        log.record(update);
                        on_event(CloneEvent::Phase(update));
                    }
                }
                on_event(CloneEvent::Output(chunk));
            },
        )
        .map_err(CloneError::Git)?;
        if let Some(update) = parser.finish() {
            log.record(update);
            on_event(CloneEvent::Phase(update));
        }

        let status = match exit {
            Exit::Cancelled => CloneStatus::Cancelled,
            Exit::CancelIncomplete => CloneStatus::CancelIncomplete,
            Exit::Exited(status) if status.success() => CloneStatus::Cloned,
            Exit::Exited(status) => {
                let failure = if github_access_hidden(&plan.source, &output.stderr) {
                    CloneFailure::NotFound
                } else {
                    classify(&output.stderr)
                };
                CloneStatus::Failed {
                    failure: if custom_ssh && failure == CloneFailure::HostKey {
                        CloneFailure::ExternalHostTrust
                    } else {
                        failure
                    },
                    code: status.code(),
                }
            }
        };
        // Only a finished clone keeps what is on disk; anything else is returned
        // to how it was, so a retry does not meet a non-empty folder.
        let disk = match status {
            CloneStatus::Cloned => DestinationAfter::Cloned,
            _ => settle(&destination, before),
        };
        Ok(CloneOutcome {
            plan: plan.clone(),
            status,
            destination,
            disk,
            phases: log.0,
            output,
            cancel_incomplete,
        })
    }

    /// Read-only preview of the same destination guard used immediately before cloning.
    pub fn check_destination(destination: &Path) -> Result<(), CloneError> {
        Self::destination_before(destination).map(|_| ())
    }

    /// The destination's original state. A symlink is not followed; only an
    /// absent path or an empty directory may be used for a clone.
    fn destination_before(destination: &Path) -> Result<Before, CloneError> {
        let failed = |error: io::Error| CloneError::Destination {
            path: destination.to_path_buf(),
            kind: error.kind(),
            message: error.to_string(),
        };
        let metadata = match fs::symlink_metadata(destination) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Before::Absent),
            Err(error) => return Err(failed(error)),
            Ok(metadata) => metadata,
        };
        if metadata.is_dir() {
            let mut entries = fs::read_dir(destination).map_err(failed)?;
            match entries.next() {
                None => return Ok(Before::Empty),
                Some(Err(error)) => return Err(failed(error)),
                Some(Ok(_)) => {}
            }
        }
        Err(CloneError::Plan(ClonePlanError::DestinationExists {
            path: destination.to_path_buf(),
        }))
    }
}

/// The latest update per phase, in the order the phases first appeared.
#[derive(Default)]
struct PhaseLog(Vec<PhaseUpdate>);

impl PhaseLog {
    fn record(&mut self, update: PhaseUpdate) {
        match self.0.iter_mut().find(|seen| seen.phase == update.phase) {
            Some(seen) => *seen = update,
            None => self.0.push(update),
        }
    }
}

/// Returns the destination to how it was before Git ran and reports what is on
/// disk now. Only what this clone created is removed:
///
/// - a destination that did not exist is removed with everything in it;
/// - a destination that existed empty keeps the folder and loses only the
///   entries the clone put inside, so the folder the user chose survives.
///
/// A failed removal is reported, never retried and never widened: the leftover
/// path is the destination itself. Removing a folder is not atomic — on Linux
/// `remove_dir_all` empties the folder first and then fails on the folder's own
/// entry when the parent cannot be written, so a reported leftover can be an
/// empty folder (observed in `a_cleanup_that_cannot_remove_what_git_left_...`).
fn settle(destination: &Path, before: Before) -> DestinationAfter {
    match before {
        Before::Absent => match fs::remove_dir_all(destination) {
            Ok(()) => DestinationAfter::Nothing,
            Err(error) if error.kind() == io::ErrorKind::NotFound => DestinationAfter::Nothing,
            Err(error) => partial(destination, &error),
        },
        Before::Empty => match remove_contents(destination) {
            Ok(()) if fs::symlink_metadata(destination).is_err() => DestinationAfter::Nothing,
            Ok(()) => DestinationAfter::EmptyDirectory,
            Err(error) => partial(destination, &error),
        },
    }
}

fn partial(destination: &Path, error: &io::Error) -> DestinationAfter {
    DestinationAfter::Partial {
        entries: count_entries(destination),
        cleanup_error: error.to_string(),
    }
}

/// Removes what is inside a directory, keeping the directory. Symbolic links are
/// removed as links, never followed.
fn remove_contents(directory: &Path) -> io::Result<()> {
    match fs::read_dir(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let path = entry.path();
                // `DirEntry::file_type` does not follow a symbolic link.
                if entry.file_type()?.is_dir() {
                    fs::remove_dir_all(&path)?;
                } else {
                    fs::remove_file(&path)?;
                }
            }
        }
    }
    Ok(())
}

fn count_entries(directory: &Path) -> usize {
    fs::read_dir(directory).map_or(0, |entries| entries.flatten().count())
}

/// The typed kind of a failure from the text Git printed. The child runs with
/// `LC_ALL=C`, so this reads English; the first matching rule wins, and the
/// patterns are the messages Git and the transports print.
fn classify(stderr: &[u8]) -> CloneFailure {
    let text = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    let names_repository = text.contains("repository");
    if has(&[
        "host key verification failed",
        "remote host identification has changed",
        "no matching host key type",
    ]) {
        CloneFailure::HostKey
    } else if has(&["already exists and is not an empty directory"]) {
        CloneFailure::DestinationExists
    } else if has(&[
        "authentication failed",
        "terminal prompts disabled",
        "could not read username",
        "could not read password",
        "unable to get password from user",
        "permission denied (publickey",
        "no supported authentication methods",
        "invalid username or password",
        "returned error: 401",
        "returned error: 403",
    ]) {
        CloneFailure::Authentication
    } else if has(&[
        "repository not found",
        "does not appear to be a git repository",
    ]) || (names_repository && has(&["does not exist", "not found"]))
    {
        CloneFailure::NotFound
    } else if has(&[
        "could not resolve host",
        "connection refused",
        "connection timed out",
        "connection reset",
        "network is unreachable",
        "no route to host",
        "operation timed out",
        "failed to connect",
        "unable to access",
    ]) {
        CloneFailure::Network
    } else {
        CloneFailure::Other
    }
}

/// GitHub returns the same 401 for a missing repository and one without access.
/// Git can ask for credentials before it displays the HTTP response body.
fn github_access_hidden(source: &CloneSource, stderr: &[u8]) -> bool {
    if source.transport != Transport::Https {
        return false;
    }
    let authority = source
        .url
        .split_once("://")
        .map_or("", |(_, rest)| rest.split('/').next().unwrap_or_default());
    authority.eq_ignore_ascii_case("github.com")
        && String::from_utf8_lossy(stderr).lines().any(|line| {
            line == "fatal: unable to get password from user"
                || (line.starts_with("fatal: could not read Username for ")
                    && line.ends_with(": terminal prompts disabled"))
        })
}

fn custom_ssh_environment() -> bool {
    std::env::var_os("GIT_SSH_COMMAND").is_some() || std::env::var_os("GIT_SSH").is_some()
}

/// A missing parent must not be created before host-key review.
fn existing_parent(parent: &Path) -> &Path {
    parent
        .ancestors()
        .find(|path| path.is_dir())
        .unwrap_or_else(|| Path::new("."))
}

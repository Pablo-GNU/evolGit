//! SSH host keys: detection and acceptance for clone URLs (T5, D11).
//!
//! A clone of an `ssh://`, scp-like or `ssh://host:port` URL needs the remote
//! host key to be trusted by the environment that runs Git. This module answers
//! three questions before anything is trusted, and writes the trust store only
//! after an explicit acceptance of the exact fingerprint shown:
//!
//! 1. Does the environment already know the host key? [`SshHostKeys::inspect`]
//!    reports [`HostKeyState::Known`], [`HostKeyState::Unknown`] or
//!    [`HostKeyState::Changed`] for the host and port of a clone URL.
//! 2. Which key does the server present? The report carries the key type, the
//!    SHA-256 fingerprint and the public key line, so a screen can show them
//!    before any decision ([`HostKeyReport::keys`]).
//! 3. Does an acceptance still match the key the user saw?
//!    [`SshHostKeys::accept`] fetches the key again and refuses when the
//!    fingerprint differs (the time-of-check/time-of-use guard), refuses a
//!    changed key outright (never a "replace" path) and appends the key to the
//!    user `known_hosts` only when the host and key type are not already there.
//!
//! Nothing here runs a shell, writes another SSH file, sets
//! `StrictHostKeyChecking=no` or `accept-new`, or trusts a key on its own: every
//! command is an argument array with a bounded time, no TTY, and the
//! environment rules of the crate ([`crate::runner`]).
//!
//! ## The tools each path needs
//!
//! | Path | Tools | What it does |
//! | --- | --- | --- |
//! | configuration | `ssh -G -p <port> <host>` | Prints the effective configuration without connecting: `hostname`, `port`, `hashknownhosts`, `userknownhostsfile` and `globalknownhostsfile`. A `Match exec` in the user's own configuration runs, exactly as it would for `ssh` itself. Only the standalone inspector falls back to `<home>/.ssh/known_hosts` when `ssh` is missing or fails. Clones require the resolved files. |
//! | presented key | `ssh-keyscan -p <port> -t rsa,ecdsa,ed25519 -T <secs> <host>` | Fetches the keys the server presents, for display and comparison only. Nothing fetched here is trusted. |
//! | fingerprint | `ssh-keygen -E sha256 -lf -` | Turns a presented key into the `SHA256:…` fingerprint shown to the user. `-E sha256` is explicit because `FingerprintHash` can be `md5` in the user's configuration. |
//! | known-key lookup | `ssh-keygen -F <host or [host]:port> -f <file>` | Reads the matching entries of each configured `known_hosts` (plain and hashed). Entries are compared by key type and key material, never by their text. |
//! | hashed write | `ssh-keygen -H -f <file>` | Hashes the new entry in a disposable file when the environment sets `HashKnownHosts yes`; the hashed line is then appended to the real file, which is never rewritten. |
//!
//! All of them are OpenSSH's own tools. A missing tool is
//! [`SshError::ToolMissing`], and the tools can be replaced for embedding or
//! testing ([`SshTools`], not exposed through IPC).
//!
//! ## Whose `known_hosts` is written
//!
//! `known_hosts` is resolved by the `ssh` binary the environment's Git invokes,
//! and this module asks that environment's own `ssh -G`, so the answer follows
//! the same `ssh_config` (`UserKnownHostsFile`, `GlobalKnownHostsFile`,
//! `HashKnownHosts`, `Host` blocks, `~` expansion by that `ssh`).
//!
//! - Linux OpenSSH: the first `UserKnownHostsFile` entry, by default
//!   `~/.ssh/known_hosts`, expanded from the password database rather than
//!   `$HOME`. VERIFIED for the read path on Linux; the write path is covered by
//!   the tests here with disposable files.
//! - Git for Windows' bundled `ssh` (MSYS2): its home comes from the environment
//!   Git sets (`HOME`, else `HOMEDRIVE`/`HOMEPATH`, else `USERPROFILE`) and from
//!   the MSYS2 passwd emulation, so `known_hosts` usually lives under the
//!   Windows user profile. Because this module runs `ssh -G` from the same
//!   environment Git runs in, it follows whatever that `ssh` resolves. UNVERIFIED
//!   on Windows.
//! - Windows OpenSSH (`%WINDIR%\System32\OpenSSH\ssh.exe`): `~` resolves to
//!   `%USERPROFILE%`, so `known_hosts` is `%USERPROFILE%\.ssh\known_hosts`.
//!   UNVERIFIED on Windows.
//! - A WSL distribution's agent: that distribution's OpenSSH and its own home.
//!   UNVERIFIED on Windows; the same code runs unchanged inside the agent.
//!
//! Where the environments differ, the difference is which `ssh` and home the
//! process has, not a branch in this module.

mod known_hosts;
mod remote;
mod tools;

pub use remote::SshRemote;

/// The port an SSH URL without one connects to.
pub const DEFAULT_PORT: u16 = 22;

use known_hosts::Entry;
pub(crate) use known_hosts::SshConfig;
pub(crate) use remote::explicit_port;

/// Managed clones neither prompt nor let OpenSSH add or replace trust entries.
pub(crate) const CLONE_OPTIONS: [&str; 6] = [
    "-o",
    "BatchMode=yes",
    "-o",
    "StrictHostKeyChecking=yes",
    "-o",
    "UpdateHostKeys=no",
];
use std::{
    fmt, io,
    path::{Path, PathBuf},
    time::Duration,
};

/// How the environment's `known_hosts` relates to the key the server presents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostKeyState {
    /// No entry for the host and key type: a first-time key, acceptable by hand.
    Unknown,
    /// The presented key is already trusted for this host and port.
    Known,
    /// An entry for this host and key type holds a different key. Never acceptable.
    Changed,
}

impl HostKeyState {
    /// The stable name used by the IPC layer.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Known => "known",
            Self::Changed => "changed",
        }
    }
}

/// One key the server presented, as shown before any trust decision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshKey {
    /// The key type as OpenSSH names it, for example `ssh-ed25519`.
    pub key_type: String,
    /// `SHA256:…` as `ssh-keygen -lf -` prints it.
    pub fingerprint_sha256: String,
    /// The `<type> <base64>` fields of the `known_hosts` line an acceptance
    /// appends.
    pub public_key: String,
}

/// The answer of [`SshHostKeys::inspect`]: what the user is asked about.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostKeyReport {
    /// The host `ssh` would use for `known_hosts`, after its own configuration.
    pub host: String,
    pub port: u16,
    /// The user in the clone URL, when it has one.
    pub user: Option<String>,
    pub state: HostKeyState,
    /// Every key presented, one per key type, in `ssh-keyscan` order.
    pub keys: Vec<SshKey>,
    /// The file an acceptance would append to, when the environment names one.
    pub user_known_hosts: Option<PathBuf>,
}

/// What the user accepted: the exact key type and fingerprint the screen showed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AcceptedKey {
    pub key_type: String,
    pub fingerprint_sha256: String,
}

impl AcceptedKey {
    pub fn new(key_type: impl Into<String>, fingerprint_sha256: impl Into<String>) -> Self {
        Self {
            key_type: key_type.into(),
            fingerprint_sha256: fingerprint_sha256.into(),
        }
    }
}

/// Whether an acceptance had to write the key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Acceptance {
    /// Appended to this `known_hosts`; existing lines are untouched.
    Written { path: PathBuf },
    /// The key is already trusted; nothing was written.
    AlreadyKnown,
}

/// An acceptance checked against the presented keys and the trust store, with
/// any required hashing complete. Finishing it runs no subprocesses.
pub(crate) struct PendingAcceptance(Option<(PathBuf, String)>);

impl PendingAcceptance {
    pub(crate) fn finish(self) -> Result<Acceptance, SshError> {
        let Some((path, line)) = self.0 else {
            return Ok(Acceptance::AlreadyKnown);
        };
        known_hosts::append(&path, &line)?;
        Ok(Acceptance::Written { path })
    }
}

/// The OpenSSH programs this module runs. Overridable for embedding and tests.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshTools {
    pub keyscan: PathBuf,
    pub keygen: PathBuf,
    pub ssh: PathBuf,
}

impl Default for SshTools {
    fn default() -> Self {
        let ssh = tools::find_program("ssh", None).unwrap_or_else(|| PathBuf::from("ssh"));
        let sibling = ssh.parent().filter(|dir| dir.is_absolute());
        Self {
            keyscan: tools::find_program("ssh-keyscan", sibling)
                .unwrap_or_else(|| PathBuf::from("ssh-keyscan")),
            keygen: tools::find_program("ssh-keygen", sibling)
                .unwrap_or_else(|| PathBuf::from("ssh-keygen")),
            ssh,
        }
    }
}

/// Host-key detection and acceptance for one environment.
#[derive(Clone, Debug)]
pub struct SshHostKeys {
    tools: SshTools,
    home: Option<PathBuf>,
    timeout: Duration,
}

impl Default for SshHostKeys {
    fn default() -> Self {
        Self {
            tools: SshTools::default(),
            home: None,
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

/// How long each OpenSSH tool may take.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
/// Key types asked of `ssh-keyscan`, in the order the report lists them.
const KEY_TYPES: &str = "rsa,ecdsa,ed25519";

impl SshHostKeys {
    /// Uses the OpenSSH tools from PATH, the process home and a 15-second limit.
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the OpenSSH programs. Not exposed through IPC.
    pub fn with_tools(mut self, tools: SshTools) -> Self {
        self.tools = tools;
        self
    }

    /// The home whose `~` the configuration resolves through, when it is set
    /// before the tools run. The app leaves it unset, so the environment's own
    /// home applies; tests point it at a disposable directory.
    pub fn with_home(mut self, home: impl Into<PathBuf>) -> Self {
        self.home = Some(home.into());
        self
    }

    /// Sets the time limit for each OpenSSH invocation.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn home(&self) -> Option<PathBuf> {
        self.home.clone().or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from)
        })
    }
}

/// A host-key operation failed. Every variant is a stable error kind:
///
/// | kind | variant |
/// | --- | --- |
/// | `not_applicable` | [`SshError::NotApplicable`] |
/// | `invalid_url` | [`SshError::InvalidUrl`] |
/// | `tool_missing` | [`SshError::ToolMissing`] |
/// | `tool_failed` | [`SshError::ToolFailed`] |
/// | `timeout` | [`SshError::Timeout`] |
/// | `unreachable` | [`SshError::Unreachable`] |
/// | `unsupported_key_exchange` | [`SshError::UnsupportedKeyExchange`] |
/// | `host_key_changed` | [`SshError::ChangedKey`] |
/// | `fingerprint_mismatch` | [`SshError::FingerprintMismatch`] |
/// | `external_trust_required` | [`SshError::ExternalTrustRequired`] |
/// | `git_ssh_config_unreadable` | [`SshError::GitSshConfigUnreadable`] |
/// | `review_stale` | [`SshError::ReviewStale`] |
/// | `no_known_hosts_file` | [`SshError::NoKnownHostsFile`] |
/// | `known_hosts_write` | [`SshError::KnownHostsWrite`] |
/// | `io` | [`SshError::Io`] |
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum SshError {
    /// The URL is not an SSH URL, so host keys do not apply to it.
    NotApplicable { url: String },
    /// The text looks like an SSH URL but cannot be used.
    InvalidUrl { url: String, reason: String },
    /// An OpenSSH tool is not installed or not executable.
    ToolMissing { tool: String },
    /// An OpenSSH tool exited unsuccessfully.
    ToolFailed {
        tool: String,
        code: Option<i32>,
        stderr: String,
    },
    /// An OpenSSH tool did not finish in time and was killed.
    Timeout { tool: String, after: Duration },
    /// `ssh-keyscan` presented no key for the host.
    Unreachable { detail: String },
    /// The local `ssh-keyscan` does not support the server's key exchange method.
    UnsupportedKeyExchange,
    /// The environment knows a different key for this host and key type; an
    /// acceptance of it is refused and nothing is written.
    ChangedKey {
        host: String,
        port: u16,
        key_type: String,
    },
    /// The key presented now differs from the one the user accepted.
    FingerprintMismatch {
        accepted: String,
        presented: Vec<String>,
    },
    /// The environment names no user `known_hosts`, so there is nowhere to write.
    NoKnownHostsFile,
    /// Git uses a custom SSH command; EvolGit cannot determine its trust store.
    ExternalTrustRequired,
    /// Git's SSH settings could not be established during acceptance.
    GitSshConfigUnreadable,
    /// No unambiguous review covers the current SSH configuration.
    ReviewStale,
    /// Writing the accepted key failed; `known_hosts` is left as it was.
    KnownHostsWrite {
        path: PathBuf,
        kind: io::ErrorKind,
        message: String,
    },
    /// A read or spawn failed for another reason.
    Io {
        kind: io::ErrorKind,
        message: String,
    },
}

impl SshError {
    /// The stable name of this failure, for the IPC layer.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NotApplicable { .. } => "not_applicable",
            Self::InvalidUrl { .. } => "invalid_url",
            Self::ToolMissing { .. } => "tool_missing",
            Self::ToolFailed { .. } => "tool_failed",
            Self::Timeout { .. } => "timeout",
            Self::Unreachable { .. } => "unreachable",
            Self::UnsupportedKeyExchange => "unsupported_key_exchange",
            Self::ChangedKey { .. } => "host_key_changed",
            Self::FingerprintMismatch { .. } => "fingerprint_mismatch",
            Self::NoKnownHostsFile => "no_known_hosts_file",
            Self::ExternalTrustRequired => "external_trust_required",
            Self::GitSshConfigUnreadable => "git_ssh_config_unreadable",
            Self::ReviewStale => "review_stale",
            Self::KnownHostsWrite { .. } => "known_hosts_write",
            Self::Io { .. } => "io",
        }
    }

    pub(super) fn invalid(url: &str, reason: impl Into<String>) -> Self {
        Self::InvalidUrl {
            url: url.to_owned(),
            reason: reason.into(),
        }
    }
}

impl fmt::Display for SshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotApplicable { url } => write!(f, "Not an SSH URL: {url}"),
            Self::InvalidUrl { url, reason } => write!(f, "Invalid SSH URL {url:?}: {reason}"),
            Self::ToolMissing { tool } => write!(f, "OpenSSH tool not found: {tool}"),
            Self::ToolFailed { tool, code, stderr } => match code {
                Some(code) => write!(f, "{tool} exited with code {code}: {stderr}"),
                None => write!(f, "{tool} terminated without an exit code: {stderr}"),
            },
            Self::Timeout { tool, after } => write!(f, "{tool} timed out after {after:?}"),
            Self::Unreachable { detail } => write!(f, "No host key was presented: {detail}"),
            Self::UnsupportedKeyExchange => f.write_str(
                "The installed ssh-keyscan does not support the server's SSH key exchange method. Update OpenSSH in this environment and try again.",
            ),
            Self::ChangedKey {
                host,
                port,
                key_type,
            } => write!(
                f,
                "The host key for {host}:{port} ({key_type}) is different from the one known; \
                 it is never replaced from here"
            ),
            Self::FingerprintMismatch {
                accepted,
                presented,
            } => write!(
                f,
                "The key presented now does not match the accepted fingerprint {accepted} \
                 (presented: {presented:?})"
            ),
            Self::NoKnownHostsFile => {
                f.write_str("This environment has no user known_hosts to write to")
            }
            Self::ExternalTrustRequired => f.write_str(
                "EvolGit cannot determine Git's SSH trust store. Verify and trust this host outside EvolGit, then retry the clone.",
            ),
            Self::GitSshConfigUnreadable => f.write_str(
                "Could not read Git's SSH configuration. Check that Git runs and its configuration files are readable and valid, then accept the host key again.",
            ),
            Self::ReviewStale => f.write_str(
                "The host-key review no longer identifies one SSH trust store. Retry the clone to review the key again.",
            ),
            Self::KnownHostsWrite {
                path,
                kind,
                message,
            } => write!(f, "Cannot write {} ({kind:?}): {message}", path.display()),
            Self::Io { message, .. } => write!(f, "SSH I/O error: {message}"),
        }
    }
}

impl std::error::Error for SshError {}

impl From<io::Error> for SshError {
    fn from(error: io::Error) -> Self {
        Self::Io {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

impl SshHostKeys {
    /// Answers what this environment knows about the host key of `remote`.
    ///
    /// Nothing is trusted and nothing is written: the presented keys are
    /// fetched for display ([`HostKeyReport::keys`]) and compared with the
    /// entries of the environment's `known_hosts` files.
    pub fn inspect(&self, remote: &SshRemote) -> Result<HostKeyReport, SshError> {
        self.inspect_config(remote, &self.config(remote))
    }

    pub(crate) fn inspect_config(
        &self,
        remote: &SshRemote,
        config: &SshConfig,
    ) -> Result<HostKeyReport, SshError> {
        let presented = self.presented_keys(config)?;
        let entries = known_hosts::lookup(
            config,
            &self.tools.keygen,
            self.home.as_deref(),
            self.timeout,
        )?;
        let state = classify(&presented, &entries);
        let user_known_hosts = config.write_target().map(Path::to_path_buf);
        Ok(HostKeyReport {
            host: config.host_name.clone(),
            port: config.port,
            user: remote.user.clone(),
            state,
            keys: presented.into_iter().map(PresentedKey::into_key).collect(),
            user_known_hosts,
        })
    }

    /// Appends the key the user accepted to this environment's user
    /// `known_hosts`.
    ///
    /// The key is fetched again and only a key that is presented now with
    /// exactly the accepted fingerprint can be written (the
    /// time-of-check/time-of-use guard). The host is then classified exactly as
    /// [`SshHostKeys::inspect`] classifies it: a host whose key changed is
    /// refused with [`SshError::ChangedKey`] and nothing is written, even when
    /// the accepted key type is already trusted. A key that is already trusted
    /// on a host that did not change is not written again.
    pub fn accept(
        &self,
        remote: &SshRemote,
        accepted: &AcceptedKey,
    ) -> Result<Acceptance, SshError> {
        self.prepare_acceptance(&self.config(remote), accepted, true)?
            .finish()
    }

    pub(crate) fn prepare_acceptance(
        &self,
        config: &SshConfig,
        accepted: &AcceptedKey,
        allow_write: bool,
    ) -> Result<PendingAcceptance, SshError> {
        let target = config
            .write_target()
            .map(Path::to_path_buf)
            .ok_or(SshError::NoKnownHostsFile)?;
        let host_name = known_hosts::host_name(config);
        let presented = self.presented_keys(config)?;
        let Some(key) = presented.iter().find(|key| {
            key.key_type == accepted.key_type && key.fingerprint == accepted.fingerprint_sha256
        }) else {
            return Err(SshError::FingerprintMismatch {
                accepted: accepted.fingerprint_sha256.clone(),
                presented: presented
                    .iter()
                    .map(|presented| presented.fingerprint.clone())
                    .collect(),
            });
        };
        let entries = known_hosts::lookup(
            config,
            &self.tools.keygen,
            self.home.as_deref(),
            self.timeout,
        )?;
        // The state `inspect` reports decides the answer, so an acceptance can
        // never disagree with the screen: a host whose known key changed is
        // refused, even when the accepted key type is one of the known ones.
        if classify(&presented, &entries) == HostKeyState::Changed {
            return Err(SshError::ChangedKey {
                host: config.host_name.clone(),
                port: config.port,
                key_type: key.key_type.clone(),
            });
        }
        if entries
            .iter()
            .any(|entry| entry.key_type == key.key_type && entry.blob == key.blob)
        {
            return Ok(PendingAcceptance(None));
        }
        if !allow_write {
            return Err(SshError::ReviewStale);
        }
        let line = known_hosts::prepare_entry(
            &target,
            &host_name,
            &key.line(),
            config.hash_known_hosts,
            &self.tools.keygen,
            self.home.as_deref(),
            self.timeout,
        )?;
        Ok(PendingAcceptance(Some((target, line))))
    }

    /// The configuration that applies to `remote`, as this environment's own
    /// `ssh` resolves it; the fallback of [`known_hosts::fallback_config`] when
    /// `ssh` is missing or refuses.
    fn config(&self, remote: &SshRemote) -> SshConfig {
        let home = self.home();
        let port = remote.port.to_string();
        let output = tools::run(
            &self.tools.ssh,
            "ssh",
            &["-G", "-p", &port, &remote.host],
            None,
            self.home.as_deref(),
            self.timeout,
            None,
        );
        match output {
            Ok(output) if output.success => {
                known_hosts::parse_config(remote, &output.stdout, home.as_deref())
            }
            _ => known_hosts::fallback_config(remote, home.as_deref()),
        }
    }

    pub(crate) fn clone_command(&self) -> Result<String, SshError> {
        let program = &self.tools.ssh;
        if !program.is_absolute() {
            return Err(SshError::ToolMissing { tool: "ssh".into() });
        }
        let path = program
            .to_str()
            .ok_or_else(|| config_error("the OpenSSH path is not UTF-8"))?;
        #[cfg(windows)]
        let path = path.replace('\\', "/");
        // Git hands this value to a POSIX shell. Quote only the resolved executable;
        // the URL and host never form part of the shell command.
        Ok(format!(
            "'{}' {}",
            path.replace('\'', "'\\''"),
            CLONE_OPTIONS.join(" ")
        ))
    }

    pub(crate) fn clone_config(
        &self,
        remote: &SshRemote,
        explicit_port: bool,
        cwd: &Path,
    ) -> Result<SshConfig, SshError> {
        let mut args = vec!["-G"];
        args.extend(CLONE_OPTIONS);
        let port = remote.port.to_string();
        if explicit_port {
            args.extend(["-p", &port]);
        }
        if let Some(user) = &remote.user {
            args.extend(["-l", user]);
        }
        args.push(&remote.host);
        let output = tools::run(
            &self.tools.ssh,
            "ssh",
            &args,
            None,
            self.home.as_deref(),
            self.timeout,
            Some(cwd),
        )?;
        if !output.success {
            return Err(config_error(
                "OpenSSH could not resolve the clone's configuration",
            ));
        }
        known_hosts::clone_config(remote, &output.stdout).ok_or_else(|| {
            config_error("OpenSSH did not report unambiguous absolute known_hosts paths")
        })
    }

    /// The keys `ssh-keyscan` gets from the server, one per key type, each with
    /// the fingerprint `ssh-keygen` reports for it.
    fn presented_keys(&self, config: &SshConfig) -> Result<Vec<PresentedKey>, SshError> {
        let port = config.port.to_string();
        let seconds = self.timeout.as_secs().max(1).to_string();
        let output = tools::run(
            &self.tools.keyscan,
            "ssh-keyscan",
            &[
                "-p",
                &port,
                "-t",
                KEY_TYPES,
                "-T",
                &seconds,
                &config.host_name,
            ],
            None,
            self.home.as_deref(),
            self.timeout,
            None,
        )?;
        let mut presented: Vec<PresentedKey> = Vec::new();
        for line in output.stdout.lines() {
            let Some((key_type, blob)) = fields(line) else {
                continue;
            };
            if !tools::is_key_pair(key_type, blob) {
                continue;
            }
            // One line per address family prints the same key more than once.
            if presented
                .iter()
                .any(|key| key.key_type == key_type && key.blob == blob)
            {
                continue;
            }
            let public_key = format!("{key_type} {blob}");
            presented.push(PresentedKey {
                key_type: key_type.to_owned(),
                blob: blob.to_owned(),
                fingerprint: self.fingerprint(&public_key)?,
            });
        }
        if presented.is_empty() {
            return Err(tools::keyscan_error(&output.stderr).unwrap_or_else(|| {
                SshError::Unreachable {
                    detail: tools::keyscan_diagnostics(&output.stderr)
                        .next()
                        .map_or_else(
                            || format!("ssh-keyscan presented no key for {}", config.host_name),
                            str::to_owned,
                        ),
                }
            }));
        }
        Ok(presented)
    }

    /// The SHA-256 fingerprint of a `type base64` key line.
    fn fingerprint(&self, public_key: &str) -> Result<String, SshError> {
        let output = tools::run(
            &self.tools.keygen,
            "ssh-keygen",
            &["-E", "sha256", "-lf", "-"],
            Some(public_key.as_bytes()),
            self.home.as_deref(),
            self.timeout,
            None,
        )?;
        let found = output
            .stdout
            .split_whitespace()
            .find(|word| word.starts_with("SHA256:"));
        match found {
            Some(word) if output.success => Ok(word.to_owned()),
            _ => Err(SshError::ToolFailed {
                tool: "ssh-keygen".into(),
                code: output.code,
                stderr: if output.stderr.is_empty() {
                    no_fingerprint(&output.stdout)
                } else {
                    output.stderr
                },
            }),
        }
    }
}

fn config_error(message: &str) -> SshError {
    SshError::ToolFailed {
        tool: "ssh -G".into(),
        code: None,
        stderr: message.into(),
    }
}

/// A key the server presented, kept with its key material so a decision can
/// compare it and a write can append it.
struct PresentedKey {
    key_type: String,
    blob: String,
    fingerprint: String,
}

impl PresentedKey {
    /// The `type base64` line an acceptance appends.
    fn line(&self) -> String {
        format!("{} {}", self.key_type, self.blob)
    }

    fn into_key(self) -> SshKey {
        SshKey {
            public_key: self.line(),
            key_type: self.key_type,
            fingerprint_sha256: self.fingerprint,
        }
    }
}

/// The second and third field of an `ssh-keyscan` line, which are the key type
/// and the key material; the first is the host or address it came from.
fn fields(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut fields = line.split_whitespace();
    fields.next()?;
    Some((fields.next()?, fields.next()?))
}

fn no_fingerprint(stdout: &str) -> String {
    format!("ssh-keygen printed no SHA-256 fingerprint: {stdout:?}")
}

/// A different key for a key type the server presents is the most serious
/// answer, then a matching key, then a key this environment has never seen.
fn classify(presented: &[PresentedKey], entries: &[Entry]) -> HostKeyState {
    let mut matched = false;
    let mut differs = false;
    for key in presented {
        for entry in entries
            .iter()
            .filter(|entry| entry.key_type == key.key_type)
        {
            if entry.blob == key.blob {
                matched = true;
            } else {
                differs = true;
            }
        }
    }
    if differs {
        HostKeyState::Changed
    } else if matched {
        HostKeyState::Known
    } else {
        HostKeyState::Unknown
    }
}

//! Installs the bundled static agent inside a WSL distribution, after the user
//! confirmed it (the caller asks; nothing here prompts).
//!
//! Every command runs as `wsl.exe --distribution <name> --exec <program> <args>`:
//! no shell sees any value, and `--exec` does not expand `~`, so the home is
//! asked for first (`printenv HOME`). The agent goes to
//! `<home>/.local/share/evolgit/agent/<version>/evolgit-agent`:
//!
//! 1. the version directory must resolve, through `realpath`, to where it
//!    belongs under the resolved home: checked on its deepest existing part
//!    before `mkdir -p` creates anything, and on the whole path after it;
//! 2. an agent already there as a regular, executable file (not a link) with
//!    the bundled checksum is kept (no-op) after the same probe as in 3;
//! 3. otherwise `mktemp` in that same directory, the bundled file is streamed
//!    through stdin into it (`dd`), `sha256sum` must equal the checksum computed
//!    here on the Windows side, `chmod 0755`, `sync`, the staged file must
//!    complete the handshake (`hello`, protocol and agent version, within the
//!    request deadline), and only then `mv -fT` renames it onto the final path
//!    (atomic: same directory; a link or directory there is never followed). A
//!    failed or interrupted step removes the temporary file and leaves an
//!    existing agent in place. Before any of this, old `.evolgit-agent.??????`
//!    temporary files that an earlier failed or stalled install left in the
//!    version directory are removed (regular files older than an hour only: a
//!    recent one may be another app instance's install in progress);
//! 4. `.evolgit-installed` records the agent's SHA-256 (temp file, then
//!    rename). Only its first bytes are read, and only when it is a regular
//!    file (never a link, directory or FIFO). It is bookkeeping for
//!    [`Installer::prune`]: the agent is already
//!    in place, so a failure here is reported in [`Installed::marker_written`],
//!    not as a failed install.
//!
//! Installing never removes another version: another app instance may have
//! just installed one and handed its launcher to a client, which can relaunch
//! it at any time (D10). The app never prunes on its own. [`Installer::prune`]
//! stays as an API that nothing in the app calls; it is the only thing that
//! removes old versions, with these safeguards:
//!
//! - it applies the containment check of an install to the agents directory
//!   first, so a link above it never makes it list or delete outside the home;
//! - it deletes only a directory that holds exactly `evolgit-agent` and the
//!   marker, both regular files, with the marker matching the agent (then
//!   `rmdir`, which fails if anything appeared); any other content leaves it
//!   untouched, and nothing is ever removed recursively;
//! - only versions strictly older than the installer's own; never the one the
//!   caller says is running, an equal or a newer one;
//! - only when the marker is older than a grace period (7 days by default,
//!   [`Installer::with_prune_grace`]): an install of that version by an older
//!   app instance, which writes the marker last, is never caught half way;
//! - never while any process of the distribution runs that binary: `pgrep -f`
//!   with the binary's exact absolute path (regular-expression characters
//!   escaped), which is how every client starts it. `pgrep` exists in procps
//!   (GNU) and BusyBox, takes the same options in both, and sees every process
//!   of the distribution. Only "no match" (exit status 1, nothing printed)
//!   means unused: a match, a missing `pgrep`, any other status or output, or a
//!   signal keeps the version. This is
//!   the last check before the delete; a process that starts in between is the
//!   one gap left (the grace period makes it unlikely: an old version is no
//!   longer the one an app hands out).
//!
//! Every command has a deadline. The commands are those of GNU coreutils and
//! findutils; BusyBox is unverified (see the tracker's Risks).
//!
//! Failures use the transport codes of the client (`distro_not_found`,
//! `wsl_unavailable`, `protocol_mismatch`, `agent_failed`), so the desktop side
//! can offer a reinstall.

use std::{
    ffi::OsString,
    fs::File,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use evolgit_wire::error::IpcError;
use sha2::{Digest, Sha256};

use crate::{
    policy::{classify_stderr, stderr_text, Hint},
    session::no_console_window,
    spawn_error, AgentClient, Launcher, DEFAULT_REQUEST_TIMEOUT,
};

/// The version the bundled agent reports: `evolgit-agent` and this crate share
/// the workspace version.
pub const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The first command may boot a stopped distribution, so it waits longer than
/// the rest (the client's own start timeout is shorter than its request one).
pub const DEFAULT_INSTALL_START_TIMEOUT: Duration = Duration::from_secs(60);
/// How old a version's marker must be before [`Installer::prune`] may remove it.
const DEFAULT_PRUNE_GRACE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How often a running command is checked against its deadline.
const POLL: Duration = Duration::from_millis(5);
/// After a command exited or was killed, how long its pipes may stay open.
const STREAM_GRACE: Duration = Duration::from_secs(1);

/// How much of a failing command's stderr goes into a message.
const STDERR_IN_MESSAGE: usize = 512;
const INSTALL_DIR: &str = ".local/share/evolgit/agent";
const BINARY_NAME: &str = "evolgit-agent";
/// Written after a promotion: the SHA-256 of the agent next to it. A version
/// directory is the installer's only if this matches that agent.
const MARKER: &str = ".evolgit-installed";
/// A marker holds a 64-digit checksum and a newline. One byte more than this is
/// read, so that whatever else is at that path is never captured whole and a
/// file that reaches that extra byte is malformed, whatever its first bytes say.
const MARKER_MAX_BYTES: usize = 128;
/// The names `mktemp` generates for the installer's temporary files (see
/// `temp_file`): six letters or digits.
const TEMP_PATTERN: &str =
    ".evolgit-agent.[A-Za-z0-9][A-Za-z0-9][A-Za-z0-9][A-Za-z0-9][A-Za-z0-9][A-Za-z0-9]";
/// A temporary file this old is an orphan, not another app instance's install
/// in progress (every command of an install has a deadline of seconds).
const ORPHAN_AGE_MINUTES: &str = "+60";
/// The only regular files a prunable directory holds, as a `find` expression.
const OURS: &str = "( -type f ( -name evolgit-agent -o -name .evolgit-installed ) )";

/// Where `version` of the agent goes, in the form shown to the user: `~` is the
/// distribution's home, which is only known once the distribution runs.
pub fn install_path_hint(version: &str) -> String {
    format!("~/{INSTALL_DIR}/{version}/{BINARY_NAME}")
}

/// The agent file shipped with the Windows app, with its SHA-256.
#[derive(Clone, Debug)]
pub struct AgentBundle {
    path: PathBuf,
    sha256: String,
}

impl AgentBundle {
    /// Reads the whole file to compute its checksum.
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        let mut file = File::open(&path)?;
        let mut hasher = Sha256::new();
        let mut chunk = [0u8; 64 * 1024];
        loop {
            match file.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => hasher.update(&chunk[..read]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        let sha256 = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(Self { path, sha256 })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Lowercase hexadecimal.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Installed {
    pub distro: String,
    pub version: String,
    /// Absolute path inside the distribution; what [`Launcher::wsl`] runs.
    pub path: String,
    /// False when the agent was already there with the right checksum.
    pub copied: bool,
    /// False when the ownership marker could not be written. The agent is
    /// installed and usable; [`Installer::prune`] leaves such a directory alone.
    pub marker_written: bool,
}

pub struct Installer {
    program: PathBuf,
    prefix: Vec<OsString>,
    distro: String,
    version: String,
    request_timeout: Duration,
    start_timeout: Duration,
    prune_grace: Duration,
}

pub(crate) struct Output {
    pub(crate) success: bool,
    /// `None` when the process was killed by a signal.
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

impl Output {
    fn text(&self) -> String {
        let text = String::from_utf8_lossy(&self.stdout);
        text.strip_suffix('\n').unwrap_or(&text).to_owned()
    }
}

/// What the helper threads of one command report.
enum Event {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    Written(io::Result<()>),
}

impl Installer {
    /// Production installer: `wsl.exe`, for `version` of the agent (normally
    /// [`AGENT_VERSION`]).
    pub fn new(distro: &str, version: &str) -> Self {
        Self::via("wsl.exe", Vec::<OsString>::new(), distro, version)
    }

    /// Like [`Installer::new`] through another program (a fake `wsl` in tests);
    /// `prefix` goes before the `wsl.exe` arguments.
    pub fn via<I, A>(program: impl Into<PathBuf>, prefix: I, distro: &str, version: &str) -> Self
    where
        I: IntoIterator<Item = A>,
        A: Into<OsString>,
    {
        Self {
            program: program.into(),
            prefix: prefix.into_iter().map(Into::into).collect(),
            distro: distro.into(),
            version: version.into(),
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            start_timeout: DEFAULT_INSTALL_START_TIMEOUT,
            prune_grace: DEFAULT_PRUNE_GRACE,
        }
    }

    /// The deadline of every command, and the longer one of the first command,
    /// which may have to start a stopped distribution.
    pub fn with_timeouts(mut self, request: Duration, start: Duration) -> Self {
        self.request_timeout = request;
        self.start_timeout = start;
        self
    }

    /// How old a version's marker must be for [`Installer::prune`] to remove it.
    pub fn with_prune_grace(mut self, grace: Duration) -> Self {
        self.prune_grace = grace;
        self
    }

    /// The launcher of an installed agent; for the production installer it is
    /// exactly `Launcher::wsl(distro, installed.path)`.
    pub fn launcher(&self, installed: &Installed) -> Launcher {
        Launcher::wsl_via(&self.program, &self.prefix, &self.distro, &installed.path)
    }

    /// Installs `bundle` unless it is already installed, and checks that the new
    /// agent answers the handshake. Other versions are never touched (see
    /// [`Installer::prune`]). Every command has a deadline: a hung launcher is
    /// killed and the install fails with `agent_failed` naming the step.
    pub fn install(&self, bundle: &AgentBundle) -> Result<Installed, IpcError> {
        if !is_plain_version(&self.version) {
            return Err(IpcError::agent_failed(format!(
                "The agent version {:?} is not a valid directory name",
                self.version
            )));
        }
        let home = self.home(self.start_timeout)?;
        let dir = format!("{home}/{INSTALL_DIR}/{}", self.version);
        let path = format!("{dir}/{BINARY_NAME}");

        // Before creating anything, and again after: a link above the version
        // directory must not make `mkdir` create it somewhere else.
        self.check_contained(&home, &dir)?;
        self.run("create the install directory", &["mkdir", "-p", &dir], None)?;
        self.check_contained(&home, &dir)?;
        self.sweep_orphans(&dir);

        let copied = !self.is_installed(&path, bundle.sha256())?;
        if copied {
            self.copy(bundle, &dir, &path)?;
        } else {
            self.probe(&path)?;
        }
        // The agent is in place: the marker only serves `prune`.
        let marker_written = self.mark(&dir, bundle.sha256()).is_ok();
        Ok(Installed {
            distro: self.distro.clone(),
            version: self.version.clone(),
            path,
            copied,
            marker_written,
        })
    }

    /// Removes older version directories that this installer owns, other than
    /// `running`, and returns their names; the module documentation lists what
    /// keeps a version (not owned, not older, marker younger than the grace
    /// period, a process running its binary). A directory that cannot be removed
    /// or checked is skipped, not an error. An agents directory that resolves
    /// outside the home is an error and nothing is listed or removed. Nothing
    /// in the app calls it (D10): a running-process check cannot know which
    /// versions another app instance's client may still relaunch.
    pub fn prune(&self, running: Option<&str>) -> Result<Vec<String>, IpcError> {
        let home = self.home(self.start_timeout)?;
        let agents = format!("{home}/{INSTALL_DIR}");
        // As in `install`, before anything is listed: a link above `agents`
        // must not make `find` walk, and `find -delete` remove, elsewhere.
        self.check_contained(&home, &agents)?;
        Ok(self.remove_older(&agents, running))
    }

    /// The installed agent's version and SHA-256, read-only: the newest version
    /// directory this installer owns (its marker matches the agent next to it,
    /// see [`Installer::prune`]), the bundled version first when it is one of
    /// them. `None` when there is none. It writes nothing and every command has
    /// the request deadline, the home lookup too: it never waits for a
    /// distribution to start, so call it only for a running one.
    pub fn installed_agent(&self) -> Result<Option<(String, String)>, IpcError> {
        let home = self.home(self.request_timeout)?;
        let agents = format!("{home}/{INSTALL_DIR}");
        // Only a directory that is confirmed missing means nothing is installed.
        if self.confirmed_absent("-d", &agents, &home)? {
            return Ok(None);
        }
        let listing = self.run_checked(
            "list the installed versions",
            &[
                "find",
                &agents,
                "-mindepth",
                "1",
                "-maxdepth",
                "1",
                "-type",
                "d",
                "-print0",
            ],
        )?;
        // A scan that fails on a directory that exists says nothing about it.
        let listing = require("list the installed versions", listing)?;
        let prefix = format!("{agents}/");
        let mut owned = Vec::new();
        for entry in listing.stdout.split(|byte| *byte == 0) {
            let entry = String::from_utf8_lossy(entry);
            let Some(name) = entry.strip_prefix(&prefix) else {
                continue;
            };
            if is_plain_version(name) {
                if let Some(sha256) = self.owned_checksum(&format!("{agents}/{name}"))? {
                    owned.push((name.to_owned(), sha256));
                }
            }
        }
        let bundled = owned.iter().position(|(name, _)| *name == self.version);
        Ok(match bundled {
            Some(at) => Some(owned.swap_remove(at)),
            None => owned.into_iter().max_by_key(|(name, _)| version_key(name)),
        })
    }

    /// `--exec` does not expand `~`, and the distribution's own home is the
    /// one that matters, so ask it. This is the first command, so it may boot
    /// the distribution: `install` gives it the start timeout, the read-only
    /// probe the request one.
    fn home(&self, timeout: Duration) -> Result<String, IpcError> {
        let step = "resolve the home directory";
        let output = self.exec(step, &["printenv", "HOME"], None, timeout)?;
        let output = require(step, output)?;
        let home = output.text();
        if !home.starts_with('/') || home.chars().any(char::is_control) {
            return Err(IpcError::agent_failed(format!(
                "The distribution's home is not an absolute path: {home:?}"
            )));
        }
        // The home `/` becomes "", so that joining never produces `//`.
        Ok(home.trim_end_matches('/').to_owned())
    }

    /// True when `path` is a regular file (not a link, which is replaced, not
    /// trusted), executable, with the expected checksum. Anything else,
    /// including a missing file, means "install".
    fn is_installed(&self, path: &str, sha256: &str) -> Result<bool, IpcError> {
        let Some(found) = self.checksum("check the installed agent", path)? else {
            return Ok(false);
        };
        let is = |flags: &[&str]| -> Result<bool, IpcError> {
            let mut args = vec!["test"];
            args.extend(flags);
            args.push(path);
            Ok(self
                .run_unchecked("test the installed agent", &args)?
                .success)
        };
        Ok(found == sha256 && is(&["-f"])? && !is(&["-L"])? && is(&["-x"])?)
    }

    /// A symlink above the version directory could aim the temporary file, the
    /// rename, the probe and the cleanup at someone else's files: do nothing then.
    /// The deepest part of `dir` that exists must resolve to where it should be;
    /// the rest does not exist yet, so nothing is created before this passes.
    fn check_contained(&self, home: &str, dir: &str) -> Result<(), IpcError> {
        let real_home = self.real(if home.is_empty() { "/" } else { home })?;
        let mut deepest = dir;
        while deepest.len() > home.len() && !self.exists(deepest)? {
            deepest = deepest.rsplit_once('/').map_or(home, |(parent, _)| parent);
        }
        let real_deepest = if deepest == home {
            real_home.clone()
        } else {
            self.real(deepest)?
        };
        if is_agent_tree(&real_home, &real_deepest, &deepest[home.len()..]) {
            return Ok(());
        }
        Err(IpcError::agent_failed(format!(
            "{dir} resolves outside the agent tree; nothing was written"
        )))
    }

    fn exists(&self, path: &str) -> Result<bool, IpcError> {
        let output = self.run_unchecked("look for the install directory", &["test", "-e", path])?;
        Ok(output.success)
    }

    /// One operand and no options: not every `realpath` takes them.
    fn real(&self, path: &str) -> Result<String, IpcError> {
        let output = self.run_checked("resolve a directory", &["realpath", path])?;
        match output.text() {
            real if output.success && !real.is_empty() => Ok(real),
            _ => Err(IpcError::agent_failed(format!(
                "realpath unavailable or could not resolve {path}"
            ))),
        }
    }

    /// Writes the marker (temp file, then rename) unless it already says `sha256`.
    fn mark(&self, dir: &str, sha256: &str) -> Result<(), IpcError> {
        let marker = format!("{dir}/{MARKER}");
        let current = self.read_marker(&marker)?;
        if current.is_some_and(|read| read.success && read.text() == sha256) {
            return Ok(());
        }
        let temp = self.temp_file(dir)?;
        let of = format!("of={temp}");
        let content = Box::new(Cursor::new(format!("{sha256}\n").into_bytes()));
        let result = self
            .run("write the install marker", &["dd", &of], Some(content))
            .and_then(|_| {
                self.run(
                    "move the marker into place",
                    &["mv", "-fT", &temp, &marker],
                    None,
                )
            });
        if result.is_err() {
            let _ = self.run_unchecked("remove the temporary file", &["rm", "-f", &temp]);
        }
        result.map(drop)
    }

    /// Reads the first bytes of `marker`, but only when it is a regular file: a
    /// link, directory, FIFO or device is never read, and neither is a marker
    /// longer than [`MARKER_MAX_BYTES`] (`None`: malformed, not ours). When the
    /// check itself fails, its failed output is handed back and nothing is read;
    /// the caller tells a missing marker from an error, as with a plain `cat`.
    fn read_marker(&self, marker: &str) -> Result<Option<Output>, IpcError> {
        let step = "read the install marker";
        // `find` does not follow a link, so `-type f` is true only for a regular file.
        let regular = self.run_unchecked(
            step,
            &["find", marker, "-maxdepth", "0", "-type", "f", "-print"],
        )?;
        if regular.success && regular.stdout.is_empty() {
            return Ok(None);
        }
        if !regular.success {
            return Ok(Some(regular));
        }
        let cap = (MARKER_MAX_BYTES + 1).to_string();
        let read = self.run_unchecked(step, &["head", "-c", &cap, marker])?;
        Ok((read.stdout.len() <= MARKER_MAX_BYTES).then_some(read))
    }

    /// Removes the installer's own temporary files that an install left in
    /// `dir` when its launcher failed or stalled right after `mktemp`, and
    /// whose own cleanup failed too. Only old regular files with the exact
    /// temporary name: never the agent, the marker, or a link or directory.
    /// Best effort: the next install tries again.
    fn sweep_orphans(&self, dir: &str) {
        let expression = format!("-type f -name {TEMP_PATTERN} -mmin {ORPHAN_AGE_MINUTES} -delete");
        let _ = self.find_in("remove orphaned temporary files", dir, &expression);
    }

    /// A new file in `dir`, which is where the rename that follows stays atomic.
    fn temp_file(&self, dir: &str) -> Result<String, IpcError> {
        let template = format!("{dir}/.{BINARY_NAME}.XXXXXX");
        let temp = self
            .run("create a temporary file", &["mktemp", &template], None)?
            .text();
        if !temp.starts_with(&format!("{dir}/")) || temp.contains('\n') {
            return Err(IpcError::agent_failed(format!(
                "mktemp returned an unexpected path: {temp:?}"
            )));
        }
        Ok(temp)
    }

    fn copy(&self, bundle: &AgentBundle, dir: &str, path: &str) -> Result<(), IpcError> {
        let temp = self.temp_file(dir)?;
        let result = self.fill(bundle, &temp, path);
        if result.is_err() {
            // Best effort: the temporary file is ours and never the final path.
            let _ = self.run_unchecked("remove the temporary file", &["rm", "-f", &temp]);
        }
        result
    }

    fn fill(&self, bundle: &AgentBundle, temp: &str, path: &str) -> Result<(), IpcError> {
        let source = File::open(bundle.path()).map_err(|error| {
            IpcError::agent_failed(format!(
                "Could not read the bundled agent {}: {error}",
                bundle.path().display()
            ))
        })?;
        let of = format!("of={temp}");
        self.run(
            "copy the agent",
            &["dd", &of, "bs=64k"],
            Some(Box::new(source)),
        )?;
        let Some(copied) = self.checksum("verify the copy", temp)? else {
            return Err(IpcError::agent_failed(
                "Could not verify the copied agent: sha256sum unavailable or produced no checksum",
            ));
        };
        if copied != bundle.sha256() {
            return Err(IpcError::agent_failed(format!(
                "The copied agent has a different checksum (checksum mismatch: expected {}, got {copied})",
                bundle.sha256()
            )));
        }
        self.run("set the permissions", &["chmod", "0755", temp], None)?;
        // The data must be on disk before the rename can make it the agent.
        self.run("flush the copy to disk", &["sync", temp], None)?;
        // The staged file has to work before it replaces a working agent.
        self.probe(temp)?;
        // `-T`: the final path is a file name, never a directory to move into
        // and never a symlink to follow; a directory there makes `mv` fail.
        self.run(
            "move the agent into place",
            &["mv", "-fT", temp, path],
            None,
        )?;
        Ok(())
    }

    /// Starts the agent at `path` and requires the protocol and the version this
    /// installer is installing, within the request deadline: the distribution is
    /// running by now, so `hello` is not given the start timeout.
    fn probe(&self, path: &str) -> Result<(), IpcError> {
        let launcher = Launcher::wsl_via(&self.program, &self.prefix, &self.distro, path);
        let client =
            AgentClient::new(launcher).with_timeouts(self.request_timeout, self.request_timeout);
        client.ensure_started()?;
        match client.agent_version() {
            Some(version) if version == self.version => Ok(()),
            other => Err(IpcError::agent_failed(format!(
                "The agent reports version {other:?}, not {}",
                self.version
            ))),
        }
    }

    /// The SHA-256 of `path` as `sha256sum` prints it, or `None` when it could
    /// not be computed: a missing file, a missing `sha256sum`, or output that
    /// is not a digest.
    fn checksum(&self, step: &str, path: &str) -> Result<Option<String>, IpcError> {
        let output = self.run_checked(step, &["sha256sum", path])?;
        Ok(if output.success {
            digest(&output)
        } else {
            None
        })
    }

    fn remove_older(&self, agents: &str, running: Option<&str>) -> Vec<String> {
        let Some(keep) = version_key(&self.version) else {
            return Vec::new();
        };
        // NUL-separated, so that no directory name can pass for several.
        let Ok(listing) = self.run_unchecked(
            "list older versions",
            &[
                "find",
                agents,
                "-mindepth",
                "1",
                "-maxdepth",
                "1",
                "-type",
                "d",
                "-print0",
            ],
        ) else {
            return Vec::new();
        };
        if !listing.success {
            return Vec::new();
        }
        let prefix = format!("{agents}/");
        let mut removed = Vec::new();
        for entry in listing.stdout.split(|byte| *byte == 0) {
            let entry = String::from_utf8_lossy(entry);
            let Some(name) = entry.strip_prefix(&prefix) else {
                continue;
            };
            let older = version_key(name).is_some_and(|key| key < keep);
            if !older || name == self.version || Some(name) == running || !is_plain_version(name) {
                continue;
            }
            let target = format!("{agents}/{name}");
            // Only a directory that holds nothing but the agent and marker is ours;
            // anything else (a checkout with a file of that name) is left alone.
            if !self.owned_checksum(&target).is_ok_and(|sum| sum.is_some()) {
                continue;
            }
            let guard = format!("! {OURS} -print");
            let owned = self.find_in("check an older version", &target, &guard);
            if !owned.is_ok_and(|output| output.success && output.stdout.is_empty()) {
                continue;
            }
            // The last check before the delete: see the module documentation.
            if !self.marker_is_old(&target) || self.in_use(&format!("{target}/{BINARY_NAME}")) {
                continue;
            }
            // `rmdir` fails, and keeps the directory, if something appeared meanwhile.
            let delete = format!("{OURS} -delete");
            let cleaned = self.find_in("remove the files of an older version", &target, &delete);
            if cleaned.is_ok_and(|output| output.success)
                && self
                    .run_unchecked("remove an older version", &["rmdir", &target])
                    .is_ok_and(|output| output.success)
            {
                removed.push(name.to_owned());
            }
        }
        removed.sort();
        removed
    }

    /// True when the marker of `dir` is older than the grace period; a failed
    /// check says it is not.
    fn marker_is_old(&self, dir: &str) -> bool {
        let minutes = self.prune_grace.as_secs().div_ceil(60);
        let expression = format!("-type f -name {MARKER} -mmin +{minutes} -print");
        self.find_in("check the age of an install marker", dir, &expression)
            .is_ok_and(|output| output.success && !output.stdout.is_empty())
    }

    /// True unless it is certain that no process runs `agent`: `pgrep` answered
    /// "no match", which is exit status 1 with nothing printed. Any other status
    /// (a missing program, an error, a signal) or any output keeps the version.
    fn in_use(&self, agent: &str) -> bool {
        let pattern = regex_escaped(agent);
        match self.run_unchecked(
            "look for processes running an older agent",
            &["pgrep", "-f", &pattern],
        ) {
            Ok(output) => {
                output.code != Some(1) || !output.stdout.is_empty() || !output.stderr.is_empty()
            }
            Err(_) => true,
        }
    }

    /// The agent's SHA-256, only when the marker of `dir` records it.
    /// A missing agent or marker means "not ours"; a command that fails for any
    /// other reason, or hits its deadline, is an error: it says nothing.
    fn owned_checksum(&self, dir: &str) -> Result<Option<String>, IpcError> {
        let step = "check an older version";
        let agent = format!("{dir}/{BINARY_NAME}");
        let sum = self.run_checked(step, &["sha256sum", &agent])?;
        if !sum.success && self.confirmed_absent("-e", &agent, dir)? {
            return Ok(None);
        }
        let Some(agent) = digest(&require(step, sum)?) else {
            return Ok(None);
        };
        let step = "read the install marker";
        let marker = format!("{dir}/{MARKER}");
        // Not a regular file: not a marker, and not read.
        let Some(text) = self.read_marker(&marker)? else {
            return Ok(None);
        };
        if !text.success && self.confirmed_absent("-e", &marker, dir)? {
            return Ok(None);
        }
        Ok((require(step, text)?.text() == agent).then_some(agent))
    }

    /// True only when `path` is confirmed not to be there: `test <flag> path`
    /// fails while `test -d witness` (a directory that must exist) succeeds, so
    /// the failure is `test`'s answer and not `test` being broken. The text of
    /// an error is not used: it depends on the locale of the distribution.
    fn confirmed_absent(&self, flag: &str, path: &str, witness: &str) -> Result<bool, IpcError> {
        let there = self.run_checked("look for a path", &["test", flag, path])?;
        if there.success {
            return Ok(false);
        }
        let works = self.run_checked("look for a directory", &["test", "-d", witness])?;
        Ok(works.success)
    }

    /// `find <dir> -mindepth 1 -maxdepth 1 <expression>`, no shell.
    fn find_in(&self, step: &str, dir: &str, expression: &str) -> Result<Output, IpcError> {
        let mut args = vec!["find", dir, "-mindepth", "1", "-maxdepth", "1"];
        args.extend(expression.split(' '));
        self.run_unchecked(step, &args)
    }

    /// Runs a command and fails on a non-zero exit.
    fn run(
        &self,
        step: &str,
        args: &[&str],
        input: Option<Box<dyn Read + Send>>,
    ) -> Result<Output, IpcError> {
        let output = self.exec(step, args, input, self.request_timeout)?;
        require(step, output)
    }

    /// Like [`Installer::run`], but a plain failure of the command itself is
    /// handed back; a missing distribution or WSL is still an error.
    fn run_checked(&self, step: &str, args: &[&str]) -> Result<Output, IpcError> {
        let output = self.run_unchecked(step, args)?;
        if !output.success {
            if let Some(Hint::DistroNotFound | Hint::WslUnavailable) =
                classify_stderr(&output.stderr)
            {
                return Err(failure(step, &output));
            }
        }
        Ok(output)
    }

    /// Runs a command and hands back its exit status; only a deadline or a
    /// launcher that cannot run is an error.
    fn run_unchecked(&self, step: &str, args: &[&str]) -> Result<Output, IpcError> {
        self.exec(step, args, None, self.request_timeout)
    }

    /// Runs `wsl.exe --distribution <distro> --exec <args>` for at most
    /// `timeout`; see [`run_command`].
    fn exec(
        &self,
        step: &str,
        args: &[&str],
        input: Option<Box<dyn Read + Send>>,
        timeout: Duration,
    ) -> Result<Output, IpcError> {
        let mut command = Command::new(&self.program);
        command
            .args(&self.prefix)
            .arg("--distribution")
            .arg(&self.distro)
            .arg("--exec")
            .args(args);
        run_command(
            command,
            "Installing the EvolGit agent",
            step,
            input,
            timeout,
        )
    }
}

/// Runs `command` for at most `timeout`; `input` is streamed to its stdin. On
/// the deadline the process is killed and reaped. Threads move the pipes, so
/// that a full pipe never blocks the wait; they end when the pipes close.
/// `what` and `step` word the timeout error.
pub(crate) fn run_command(
    command: Command,
    what: &str,
    step: &str,
    input: Option<Box<dyn Read + Send>>,
    timeout: Duration,
) -> Result<Output, IpcError> {
    run_command_with(command, what, step, input, timeout, spawn_error)
}

/// [`run_command`] with its own words for a command that could not be started.
pub(crate) fn run_command_with(
    mut command: Command,
    what: &str,
    step: &str,
    input: Option<Box<dyn Read + Send>>,
    timeout: Duration,
    on_spawn_error: fn(&Path, &io::Error) -> IpcError,
) -> Result<Output, IpcError> {
    let program = PathBuf::from(command.get_program());
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_console_window(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| on_spawn_error(&program, &error))?;
    let timed_out = || {
        IpcError::agent_failed(format!(
            "{what} timed out after {timeout:?} (could not {step}); the command was stopped"
        ))
    };

    let (events, received) = mpsc::channel();
    let mut expected = 0;
    if let Some(stdout) = child.stdout.take() {
        expected += 1;
        pump(stdout, events.clone(), Event::Stdout);
    }
    if let Some(stderr) = child.stderr.take() {
        expected += 1;
        pump(stderr, events.clone(), Event::Stderr);
    }
    if let (Some(mut file), Some(mut stdin)) = (input, child.stdin.take()) {
        expected += 1;
        let events = events.clone();
        thread::spawn(move || {
            let _ = events.send(Event::Written(io::copy(&mut file, &mut stdin).map(drop)));
        });
    }
    drop(events);

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL),
            Ok(None) => {
                stop(&mut child, &received);
                return Err(timed_out());
            }
            Err(error) => {
                stop(&mut child, &received);
                return Err(IpcError::agent_failed(format!(
                    "Could not wait for {}: {error}",
                    program.display()
                )));
            }
        }
    };

    let mut output = Output {
        success: status.success(),
        code: status.code(),
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    let mut written = Ok(());
    for _ in 0..expected {
        // The process is gone, so its pipes close; something that still
        // holds them (a stray descendant) is treated as a hang.
        match received.recv_timeout(STREAM_GRACE) {
            Ok(Event::Stdout(bytes)) => output.stdout = bytes,
            Ok(Event::Stderr(bytes)) => output.stderr = bytes,
            Ok(Event::Written(result)) => written = result,
            Err(_) => return Err(timed_out()),
        }
    }
    // A failing command explains itself better than the broken pipe it caused.
    match (output.success, written) {
        (true, Err(error)) => Err(IpcError::agent_failed(format!(
            "Could not stream the agent to the distribution: {error}"
        ))),
        _ => Ok(output),
    }
}

/// Reads a pipe to its end on a thread and reports the bytes.
fn pump(
    mut pipe: impl Read + Send + 'static,
    events: mpsc::Sender<Event>,
    wrap: fn(Vec<u8>) -> Event,
) {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        // A read error ends the stream like EOF; the exit status tells the rest.
        let _ = pipe.read_to_end(&mut bytes);
        let _ = events.send(wrap(bytes));
    });
}

/// Kills and reaps the child, then lets the helper threads finish: the pipes
/// close with the process.
fn stop(child: &mut Child, received: &mpsc::Receiver<Event>) {
    let _ = child.kill();
    let _ = child.wait();
    while received.recv_timeout(STREAM_GRACE).is_ok() {}
}

/// The lowercase hex digest `sha256sum` printed, if it printed one. It
/// prefixes a backslash when the name needs escaping.
fn digest(output: &Output) -> Option<String> {
    let text = output.text();
    text.trim_start_matches('\\')
        .split_whitespace()
        .next()
        .filter(|digest| digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_lowercase)
}

fn require(step: &str, output: Output) -> Result<Output, IpcError> {
    if output.success {
        Ok(output)
    } else {
        Err(failure(step, &output))
    }
}

/// An error for a failed command: a missing distribution or WSL keeps its own
/// code, everything else is `agent_failed` with the stderr tail.
fn failure(step: &str, output: &Output) -> IpcError {
    let stderr = &output.stderr;
    let tail = stderr_text(&stderr[stderr.len().saturating_sub(STDERR_IN_MESSAGE)..]);
    match classify_stderr(stderr) {
        Some(Hint::DistroNotFound) => {
            IpcError::distro_not_found(format!("The WSL distribution was not found: {tail}"))
        }
        Some(Hint::WslUnavailable) => {
            IpcError::wsl_unavailable(format!("WSL is not available: {tail}"))
        }
        _ => IpcError::agent_failed(format!(
            "Installing the EvolGit agent failed (could not {step}): {tail}"
        )),
    }
}

/// Whether `real_path` is the resolved home plus `rest` (`/.local/share/…`).
fn is_agent_tree(real_home: &str, real_path: &str, rest: &str) -> bool {
    // The resolved home `/` must not turn into `//`.
    // The resolved `/` is "" on both sides, whatever follows it.
    real_path.trim_end_matches('/') == format!("{}{rest}", real_home.trim_end_matches('/'))
}

/// `text` as an extended regular expression that matches exactly it.
fn regex_escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\.[]{}()*+?^$|".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// A name that is safe to be one path component under the install directory.
fn is_plain_version(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

/// `1.2.3` as numbers; `None` for anything else (a pre-release, a stray name),
/// which is then never treated as older.
fn version_key(version: &str) -> Option<Vec<u64>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::is_agent_tree;

    #[test]
    fn the_agent_tree_is_under_the_resolved_home_even_when_the_home_is_root() {
        let rest = "/.local/share/evolgit/agent/0.1.0";
        assert!(is_agent_tree("/", rest, rest));
        assert!(is_agent_tree("/home/u", &format!("/home/u{rest}"), rest));
        assert!(is_agent_tree("/home/u", "/home/u", ""));
        assert!(!is_agent_tree("/home/u", "/src/evolGit/target", rest));
        // A home of `/` with none of the install directories yet.
        assert!(is_agent_tree("/", "/", ""));
        assert!(!is_agent_tree("/", "/home", ""));
        assert!(!is_agent_tree(
            "/home/u",
            &format!("/home/u{rest}"),
            "/.local"
        ));
    }
}

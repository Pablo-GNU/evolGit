//! Installs the bundled static agent inside a WSL distribution, after the user
//! confirmed it (the caller asks; nothing here prompts).
//!
//! Every command runs as `wsl.exe --distribution <name> --exec <program> <args>`:
//! no shell sees any value, and `--exec` does not expand `~`, so the home is
//! asked for first (`printenv HOME`). The agent goes to
//! `<home>/.local/share/evolgit/agent/<version>/evolgit-agent`:
//!
//! 1. an agent already there with the bundled checksum is left alone (no-op);
//! 2. otherwise `mkdir -p`, `mktemp` in that same directory, the bundled file
//!    is streamed through stdin into it (`dd`), `sha256sum` must equal the
//!    checksum computed here on the Windows side, `chmod 0755`, then `mv`
//!    renames it onto the final path (atomic: same directory). A failed or
//!    interrupted copy removes its temporary file and never touches the final
//!    path;
//! 3. the new agent must complete the handshake (`hello` and protocol version);
//!    only then are older version directories removed, never the new one, the
//!    version the caller says is running, or a newer one.
//!
//! Failures use the transport codes of the client (`distro_not_found`,
//! `wsl_unavailable`, `protocol_mismatch`, `agent_failed`), so the desktop side
//! can offer a reinstall.

use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read},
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
/// How often a running command is checked against its deadline.
const POLL: Duration = Duration::from_millis(5);
/// After a command exited or was killed, how long its pipes may stay open.
const STREAM_GRACE: Duration = Duration::from_secs(1);

/// How much of a failing command's stderr goes into a message.
const STDERR_IN_MESSAGE: usize = 512;
const INSTALL_DIR: &str = ".local/share/evolgit/agent";
const BINARY_NAME: &str = "evolgit-agent";
/// The regular files this installer writes, as a `find` expression.
const OURS: &str = "( -type f ( -name evolgit-agent -o -name .evolgit-agent.* ) )";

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
    /// Older version directories removed after the handshake. A directory that
    /// could not be removed is not an error; the next run tries again.
    pub removed: Vec<String>,
}

pub struct Installer {
    program: PathBuf,
    prefix: Vec<OsString>,
    distro: String,
    version: String,
    request_timeout: Duration,
    start_timeout: Duration,
}

struct Output {
    success: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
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
        }
    }

    /// The deadline of every command, and the longer one of the first command,
    /// which may have to start a stopped distribution.
    pub fn with_timeouts(mut self, request: Duration, start: Duration) -> Self {
        self.request_timeout = request;
        self.start_timeout = start;
        self
    }

    /// The launcher of an installed agent; for the production installer it is
    /// exactly `Launcher::wsl(distro, installed.path)`.
    pub fn launcher(&self, installed: &Installed) -> Launcher {
        Launcher::wsl_via(&self.program, &self.prefix, &self.distro, &installed.path)
    }

    /// Installs `bundle` unless it is already installed, checks that the new
    /// agent answers the handshake, then removes older versions other than
    /// `running` (the version of an agent process that is still in use).
    /// Every command has a deadline: a hung launcher is killed and the install
    /// fails with `agent_failed` naming the step.
    pub fn install(
        &self,
        bundle: &AgentBundle,
        running: Option<&str>,
    ) -> Result<Installed, IpcError> {
        if !is_plain_version(&self.version) {
            return Err(IpcError::agent_failed(format!(
                "The agent version {:?} is not a valid directory name",
                self.version
            )));
        }
        let home = self.home()?;
        let agents = format!("{home}/{INSTALL_DIR}");
        let dir = format!("{agents}/{}", self.version);
        let path = format!("{dir}/{BINARY_NAME}");

        // Before creating anything, and again after: a link above the version
        // directory must not make `mkdir` create it somewhere else.
        self.check_contained(&home, &dir)?;
        self.run("create the install directory", &["mkdir", "-p", &dir], None)?;
        self.check_contained(&home, &dir)?;

        let copied = !self.is_installed(&path, bundle.sha256())?;
        if copied {
            self.copy(bundle, &dir, &path)?;
        } else {
            self.probe(&path)?;
        }
        let installed = Installed {
            distro: self.distro.clone(),
            version: self.version.clone(),
            path,
            copied,
            removed: Vec::new(),
        };

        // The agent was probed before it became the agent: now the old ones can go.
        let removed = self.remove_older(&agents, running);
        Ok(Installed {
            removed,
            ..installed
        })
    }

    /// `--exec` does not expand `~`, and the distribution's own home is the
    /// one that matters, so ask it. This is the first command, so it may boot
    /// the distribution and gets the start timeout.
    fn home(&self) -> Result<String, IpcError> {
        let step = "resolve the home directory";
        let output = self.exec(step, &["printenv", "HOME"], None, self.start_timeout)?;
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
        let regular = [
            "find",
            path,
            "-maxdepth",
            "0",
            "-type",
            "f",
            "-executable",
            "-print",
        ];
        let output = self.run_unchecked("test the installed agent", &regular)?;
        Ok(found == sha256 && output.success && !output.stdout.is_empty())
    }

    /// A symlink above the version directory could aim the temporary file, the
    /// rename, the probe and the cleanup at someone else's files: do nothing then.
    fn check_contained(&self, home: &str, dir: &str) -> Result<(), IpcError> {
        let real_home = self.real(if home.is_empty() { "/" } else { home })?;
        if is_agent_tree(&real_home, &self.real(dir)?, &self.version) {
            return Ok(());
        }
        Err(IpcError::agent_failed(format!(
            "{dir} resolves outside the agent tree; nothing was written"
        )))
    }

    /// One operand per call: not every `realpath` takes two. `-m` accepts what
    /// does not exist yet and still resolves the links of what does.
    fn real(&self, path: &str) -> Result<String, IpcError> {
        let output = self.run_checked("resolve a directory", &["realpath", "-m", path])?;
        match output.text() {
            real if output.success && !real.is_empty() => Ok(real),
            _ => Err(IpcError::agent_failed(format!(
                "realpath unavailable or could not resolve {path}"
            ))),
        }
    }

    fn copy(&self, bundle: &AgentBundle, dir: &str, path: &str) -> Result<(), IpcError> {
        let template = format!("{dir}/.{BINARY_NAME}.XXXXXX");
        let temp = self
            .run("create a temporary file", &["mktemp", &template], None)?
            .text();
        if !temp.starts_with(&format!("{dir}/")) || temp.contains('\n') {
            return Err(IpcError::agent_failed(format!(
                "mktemp returned an unexpected path: {temp:?}"
            )));
        }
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
        self.run("copy the agent", &["dd", &of, "bs=64k"], Some(source))?;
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
        if !output.success {
            return Ok(None);
        }
        // `sha256sum` prefixes a backslash when the name needs escaping.
        let text = output.text();
        let digest = text
            .trim_start_matches('\\')
            .split_whitespace()
            .next()
            .filter(|digest| digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()));
        Ok(digest.map(str::to_lowercase))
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
            // Only a directory that holds nothing but installer files is ours;
            // anything else (a checkout with a file of that name) is left alone.
            let guard = format!("! {OURS} -print -quit");
            let owned = self.find_in("check an older version", &target, &guard);
            if !owned.is_ok_and(|output| output.success && output.stdout.is_empty()) {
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

    /// `find <dir> -mindepth 1 -maxdepth 1 <expression>`, no shell.
    fn find_in(&self, step: &str, dir: &str, expression: &str) -> Result<Output, IpcError> {
        let mut args = vec!["find", dir, "-mindepth", "1", "-maxdepth", "1"];
        args.extend(expression.split(' '));
        self.run_unchecked(step, &args)
    }

    /// Runs a command and fails on a non-zero exit.
    fn run(&self, step: &str, args: &[&str], input: Option<File>) -> Result<Output, IpcError> {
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
    /// `timeout`; `input` is streamed to the command's stdin. On the deadline
    /// the process is killed and reaped. Threads move the pipes, so that a full
    /// pipe never blocks the wait; they end when the pipes close.
    fn exec(
        &self,
        step: &str,
        args: &[&str],
        input: Option<File>,
        timeout: Duration,
    ) -> Result<Output, IpcError> {
        let mut command = Command::new(&self.program);
        command
            .args(&self.prefix)
            .arg("--distribution")
            .arg(&self.distro)
            .arg("--exec")
            .args(args)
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
            .map_err(|error| spawn_error(&self.program, &error))?;
        let timed_out = || {
            IpcError::agent_failed(format!(
                "Installing the EvolGit agent timed out after {timeout:?} (could not {step}); the command was stopped"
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
                        self.program.display()
                    )));
                }
            }
        };

        let mut output = Output {
            success: status.success(),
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

/// Whether the resolved version directory is the one under the resolved home.
fn is_agent_tree(real_home: &str, real_dir: &str, version: &str) -> bool {
    // The resolved home `/` must not turn into `//`.
    let home = real_home.trim_end_matches('/');
    real_dir == format!("{home}/{INSTALL_DIR}/{version}")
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
        let tree = "/.local/share/evolgit/agent/0.1.0";
        assert!(is_agent_tree("/", tree, "0.1.0"));
        let tree = "/home/u/.local/share/evolgit/agent/0.1.0";
        assert!(is_agent_tree("/home/u", tree, "0.1.0"));
        assert!(!is_agent_tree("/home/u", "/src/evolGit/target", "0.1.0"));
        assert!(!is_agent_tree("/home/u", tree, "0.2.0"));
    }
}

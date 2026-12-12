//! Client of the `evolgit-agent` JSON-RPC 2.0 protocol (newline-delimited JSON
//! over the agent's stdin/stdout), spawned through a launcher program: in
//! production `wsl.exe --distribution <distro> --exec <agent> --stdio`.
//!
//! One client owns one long-lived agent process. Requests are serialised (one
//! at a time, ids increase), each bounded by a timeout. A timeout, EOF, broken
//! pipe or malformed response kills the process; the client is then `Dead` and
//! the next call restarts it, with exponential backoff between attempts. A
//! restarted agent is a new process and numbers its repositories from scratch,
//! so a repository is addressed by a [`RepositoryHandle`] that remembers the
//! session (process) that opened it: a handle of an earlier session answers
//! `unknown_repository` and never reaches the new process. Any output the agent
//! sends without being asked ends the session (`agent_failed`).
//!
//! Core errors from the agent keep their slice 1 `IpcError` codes; transport
//! failures use `wsl_unavailable`, `distro_not_found`, `agent_not_installed`,
//! `agent_failed` and `protocol_mismatch`.

mod install;
mod line;
mod list;
mod policy;
mod ring;
mod session;

use std::{
    ffi::OsString,
    io, mem,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError},
    thread,
    time::{Duration, Instant},
};

use evolgit_wire::{
    dto::{GitDto, RepositoryDto, WorktreeDto, WorktreeStatusDto},
    error::IpcError,
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};

pub use install::{install_path_hint, AgentBundle, Installed, Installer, AGENT_VERSION};
pub use list::{list_verbose, ListOutput};
use policy::{classify_stderr, stderr_text, Backoff, Hint};
use ring::Ring;
use session::{Fault, Session};

/// The protocol version this client speaks; `hello` must answer the same, so an
/// agent built before a change of the wire types fails the handshake with
/// `protocol_mismatch` (which asks for a reinstall) instead of failing every
/// call. 2: `RepositoryDto` gained `environment`.
pub const PROTOCOL_VERSION: u64 = 2;
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Longer than a request: starting a stopped distribution boots it.
pub const DEFAULT_START_TIMEOUT: Duration = Duration::from_secs(20);
pub const DEFAULT_BACKOFF_INITIAL: Duration = Duration::from_millis(250);
pub const DEFAULT_BACKOFF_CAP: Duration = Duration::from_secs(5);

/// How often a request that waits for the client checks whether it is free.
const LOCK_POLL: Duration = Duration::from_millis(2);
const STDERR_CAPACITY: usize = 8 * 1024;
/// How much of the stderr tail goes into an error message.
const STDERR_IN_MESSAGE: usize = 512;
/// JSON-RPC application errors; the stable code string is in `data.code`.
const CORE_ERROR: i64 = -32000;

pub struct Launcher {
    program: PathBuf,
    args: Vec<OsString>,
}

impl Launcher {
    pub fn new<I, A>(program: impl Into<PathBuf>, args: I) -> Self
    where
        I: IntoIterator<Item = A>,
        A: Into<OsString>,
    {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
        }
    }

    /// Production launcher: `wsl.exe --distribution <distro> --exec <agent> --stdio`.
    /// `--exec` runs the agent directly, so no shell interprets anything.
    /// `agent_path` is the absolute path the installer returned ([`Installed::path`]).
    pub fn wsl(distro: &str, agent_path: &str) -> Self {
        Self::wsl_via("wsl.exe", Vec::<OsString>::new(), distro, agent_path)
    }

    /// Like [`Launcher::wsl`] through another program (a fake `wsl` in tests);
    /// `prefix` goes before the `wsl.exe` arguments.
    pub fn wsl_via<I, A>(
        program: impl Into<PathBuf>,
        prefix: I,
        distro: &str,
        agent_path: &str,
    ) -> Self
    where
        I: IntoIterator<Item = A>,
        A: Into<OsString>,
    {
        let mut args: Vec<OsString> = prefix.into_iter().map(Into::into).collect();
        args.extend(
            ["--distribution", distro, "--exec", agent_path, "--stdio"].map(OsString::from),
        );
        Self::new(program, args)
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn args(&self) -> &[OsString] {
        &self.args
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentState {
    /// Never started.
    Stopped,
    Ready,
    /// The process failed and was killed; the next call restarts it.
    Dead,
}

/// What [`AgentClient::snapshot`] read under one lock.
#[derive(Clone, Debug)]
pub struct AgentSnapshot {
    pub state: AgentState,
    pub git: Option<GitDto>,
    pub agent_version: Option<String>,
    pub last_error: Option<IpcError>,
}

enum State {
    Stopped,
    Ready(Session),
    Dead { since: Instant },
}

struct Inner {
    state: State,
    last_id: u64,
    /// Counts the successful handshakes; the first session is 1.
    session: u64,
    /// Why the latest start or session failed; reported again while backing off.
    last_error: Option<IpcError>,
    backoff: Backoff,
    agent_version: Option<String>,
    /// The `git` of the latest successful handshake; an agent that does not
    /// report one (an older build, or no usable Git) leaves it `None`.
    git: Option<GitDto>,
}

impl Inner {
    /// A session whose process is still there and whose output has not ended.
    fn running(&mut self) -> bool {
        match &mut self.state {
            State::Ready(session) => session.is_alive(),
            _ => false,
        }
    }
}

/// A repository opened by the agent, valid only for the session that opened it.
/// The fields are public so that tests can build handles; production code
/// takes them from [`AgentClient::open_repository`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepositoryHandle {
    pub id: String,
    pub session: u64,
}

#[derive(Debug)]
pub struct Opened {
    pub repository: RepositoryDto,
    pub handle: RepositoryHandle,
}

pub struct AgentClient {
    launcher: Launcher,
    request_timeout: Duration,
    start_timeout: Duration,
    /// The stderr ring of the latest process; each process gets its own.
    stderr: Mutex<Arc<Mutex<Ring>>>,
    inner: Mutex<Inner>,
}

impl AgentClient {
    pub fn new(launcher: Launcher) -> Self {
        Self {
            launcher,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            start_timeout: DEFAULT_START_TIMEOUT,
            stderr: Mutex::new(Arc::new(Mutex::new(Ring::new(STDERR_CAPACITY)))),
            inner: Mutex::new(Inner {
                state: State::Stopped,
                last_id: 0,
                session: 0,
                last_error: None,
                backoff: Backoff::new(DEFAULT_BACKOFF_INITIAL, DEFAULT_BACKOFF_CAP),
                agent_version: None,
                git: None,
            }),
        }
    }

    pub fn with_timeouts(mut self, request: Duration, start: Duration) -> Self {
        self.request_timeout = request;
        self.start_timeout = start;
        self
    }

    pub fn with_backoff(mut self, initial: Duration, cap: Duration) -> Self {
        self.inner_mut().backoff = Backoff::new(initial, cap);
        self
    }

    /// Waits for a request in flight (at most its timeout).
    pub fn state(&self) -> AgentState {
        self.snapshot().state
    }

    /// The state, the Git, the version and the last error read under one lock,
    /// so that they all describe the same agent even if a request fails and
    /// another one reconnects meanwhile. Waits for a request in flight (at most
    /// its timeout).
    pub fn snapshot(&self) -> AgentSnapshot {
        let mut inner = self.lock();
        let running = inner.running();
        let state = match inner.state {
            State::Stopped => AgentState::Stopped,
            State::Ready(_) if running => AgentState::Ready,
            State::Ready(_) | State::Dead { .. } => AgentState::Dead,
        };
        AgentSnapshot {
            state,
            git: inner.git.clone(),
            agent_version: inner.agent_version.clone(),
            last_error: inner.last_error.clone(),
        }
    }

    /// The `agentVersion` of the latest successful handshake.
    pub fn agent_version(&self) -> Option<String> {
        self.lock().agent_version.clone()
    }

    /// The Git the agent reported in the `hello` of its latest successful
    /// handshake (the shape of `RepositoryDto::git`). `None` before any
    /// handshake and when that agent reported none: it is never guessed.
    pub fn git(&self) -> Option<GitDto> {
        self.lock().git.clone()
    }

    /// Why the latest start or session failed; `None` after a successful start.
    pub fn last_error(&self) -> Option<IpcError> {
        self.lock().last_error.clone()
    }

    /// The most recent stderr output of the agent or its launcher, for
    /// diagnostics. Bounded to the last 8 KiB; kept after the process dies.
    pub fn stderr_tail(&self) -> String {
        stderr_text(&self.stderr_bytes())
    }

    /// Starts the agent and performs the handshake unless it is already
    /// running. While a previous failure is still backing off this fails fast.
    pub fn ensure_started(&self) -> Result<(), IpcError> {
        self.start(&mut self.lock())
    }

    pub fn open_repository(&self, path: &str) -> Result<Opened, IpcError> {
        let (repository, session): (RepositoryDto, u64) =
            self.call(None, "open_repository", Some(json!({ "path": path })))?;
        let handle = RepositoryHandle {
            id: repository.id.clone(),
            session,
        };
        Ok(Opened { repository, handle })
    }

    pub fn list_worktrees(
        &self,
        repository: &RepositoryHandle,
    ) -> Result<Vec<WorktreeDto>, IpcError> {
        self.call(
            Some(repository.session),
            "list_worktrees",
            Some(json!({ "repositoryId": repository.id })),
        )
        .map(|(worktrees, _)| worktrees)
    }

    /// `worktree_path_raw` is the base64 `raw` of a worktree's `PathDto`.
    pub fn worktree_status(
        &self,
        repository: &RepositoryHandle,
        worktree_path_raw: &str,
    ) -> Result<WorktreeStatusDto, IpcError> {
        self.call(
            Some(repository.session),
            "worktree_status",
            Some(json!({ "repositoryId": repository.id, "worktreePathRaw": worktree_path_raw })),
        )
        .map(|(status, _)| status)
    }

    pub fn close_repository(&self, repository: &RepositoryHandle) -> Result<(), IpcError> {
        self.call::<()>(
            Some(repository.session),
            "close_repository",
            Some(json!({ "repositoryId": repository.id })),
        )
        .map(|_| ())
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the client at most `timeout`; `None` when it stayed busy.
    fn lock_within(&self, timeout: Duration) -> Option<MutexGuard<'_, Inner>> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.inner.try_lock() {
                Ok(inner) => return Some(inner),
                Err(TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
                Err(TryLockError::WouldBlock) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return None;
                    }
                    thread::sleep(LOCK_POLL.min(left));
                }
            }
        }
    }

    fn inner_mut(&mut self) -> &mut Inner {
        self.inner.get_mut().unwrap_or_else(PoisonError::into_inner)
    }

    fn stderr_bytes(&self) -> Vec<u8> {
        let ring = Arc::clone(&self.stderr.lock().unwrap_or_else(PoisonError::into_inner));
        let bytes = ring.lock().unwrap_or_else(PoisonError::into_inner).to_vec();
        bytes
    }

    /// Returns the result and the session that produced it. The request timeout
    /// is end to end: the time spent waiting for another request to finish
    /// counts against it (starting the agent has its own timeout). A call bound to a
    /// session (`Some`) only reaches that same running process: the repository
    /// ids it carries mean nothing to any other one, and a stale handle must
    /// not even cause a restart.
    fn call<T: DeserializeOwned>(
        &self,
        bound_to: Option<u64>,
        method: &str,
        params: Option<Value>,
    ) -> Result<(T, u64), IpcError> {
        let began = Instant::now();
        let waited_out = || {
            IpcError::agent_failed(format!(
                "The EvolGit agent timed out: the request waited {:?} for another one to finish",
                self.request_timeout
            ))
        };
        let mut inner = self
            .lock_within(self.request_timeout)
            .ok_or_else(waited_out)?;
        // What is left of the request's time once it has the client.
        let timeout = self.request_timeout.saturating_sub(began.elapsed());
        if timeout.is_zero() {
            return Err(waited_out());
        }
        if let Some(session) = bound_to {
            if inner.session != session || !inner.running() {
                return Err(IpcError::unknown_repository());
            }
        }
        self.start(&mut inner)?;
        inner.last_id += 1;
        let id = inner.last_id;
        let session = inner.session;
        let State::Ready(running) = &inner.state else {
            return Err(IpcError::agent_failed("The EvolGit agent is not running"));
        };
        match request(running, id, method, params, timeout) {
            Ok(Reply::Result(value)) => match serde_json::from_value(value) {
                Ok(result) => {
                    inner.backoff.record_success();
                    Ok((result, session))
                }
                Err(error) => Err(self.fail(
                    &mut inner,
                    Fault::Malformed(format!("unexpected result for {method}: {error}")),
                )),
            },
            // The agent answered: the process is healthy even if the request failed.
            Ok(Reply::Error(error)) => {
                inner.backoff.record_success();
                Err(map_rpc_error(error))
            }
            Err(fault) => Err(self.fail(&mut inner, fault)),
        }
    }

    fn start(&self, inner: &mut Inner) -> Result<(), IpcError> {
        if matches!(inner.state, State::Ready(_)) {
            if inner.running() {
                return Ok(());
            }
            // Exited while idle: not a failed start, so replace it without backoff.
            inner.state = State::Stopped;
        }
        match &inner.state {
            State::Ready(_) => return Ok(()),
            State::Dead { since } => {
                let wait = inner.backoff.delay().saturating_sub(since.elapsed());
                if !wait.is_zero() {
                    let note =
                        format!("restart is backing off for another {} ms", wait.as_millis());
                    // Say why it failed, not only that it is waiting.
                    return Err(match &inner.last_error {
                        Some(last) => {
                            IpcError::new(&last.code, format!("{} ({note})", last.message))
                        }
                        None => IpcError::agent_failed(format!(
                            "The EvolGit agent is not running; {note}"
                        )),
                    });
                }
            }
            State::Stopped => {}
        }
        match self.handshake(inner) {
            Ok(session) => {
                inner.state = State::Ready(session);
                inner.session += 1;
                inner.last_error = None;
                Ok(())
            }
            Err(error) => {
                inner.state = State::Dead {
                    since: Instant::now(),
                };
                inner.backoff.record_failure();
                inner.last_error = Some(error.clone());
                Err(error)
            }
        }
    }

    /// Spawns the launcher and requires `hello` to answer the protocol version
    /// this client speaks. A failed session is killed when it is dropped.
    fn handshake(&self, inner: &mut Inner) -> Result<Session, IpcError> {
        // A fresh ring per process: a dead one may still write late.
        let ring = Arc::new(Mutex::new(Ring::new(STDERR_CAPACITY)));
        *self.stderr.lock().unwrap_or_else(PoisonError::into_inner) = Arc::clone(&ring);
        let session = session::spawn(&self.launcher, ring)
            .map_err(|error| spawn_error(self.launcher.program(), &error))?;
        inner.last_id += 1;
        match request(&session, inner.last_id, "hello", None, self.start_timeout) {
            Ok(Reply::Result(hello)) => match hello.get("protocolVersion").and_then(Value::as_u64) {
                Some(PROTOCOL_VERSION) => {
                    inner.agent_version = hello["agentVersion"].as_str().map(str::to_owned);
                    inner.git = hello
                        .get("git")
                        .and_then(|git| serde_json::from_value(git.clone()).ok());
                    Ok(session)
                }
                Some(other) => Err(IpcError::protocol_mismatch(format!(
                    "The EvolGit agent speaks protocol version {other}; this app needs version {PROTOCOL_VERSION}"
                ))),
                None => Err(self.describe(
                    &session,
                    Fault::Malformed("hello has no protocolVersion".into()),
                    true,
                )),
            },
            Ok(Reply::Error(error)) => Err(IpcError::agent_failed(format!(
                "The EvolGit agent rejected the handshake ({}): {}",
                error.code, error.message
            ))),
            Err(fault) => Err(self.describe(&session, fault, true)),
        }
    }

    /// A transport failure on a running session: kills it and marks the client dead.
    fn fail(&self, inner: &mut Inner, fault: Fault) -> IpcError {
        let state = mem::replace(
            &mut inner.state,
            State::Dead {
                since: Instant::now(),
            },
        );
        inner.backoff.record_failure();
        let error = match state {
            State::Ready(session) => self.describe(&session, fault, false),
            _ => IpcError::agent_failed(fault.to_string()),
        };
        inner.last_error = Some(error.clone());
        error
    }

    /// Maps a transport fault to its stable code. While starting, the launcher's
    /// stderr can say why (a hint, not authoritative: T5's installer is).
    fn describe(&self, session: &Session, fault: Fault, starting: bool) -> IpcError {
        let closed = matches!(fault, Fault::Closed | Fault::Io(_));
        if closed {
            session.settle_stderr();
        }
        let stderr = session.stderr_bytes();
        let tail = stderr_text(&stderr[stderr.len().saturating_sub(STDERR_IN_MESSAGE)..]);
        if starting && closed {
            match classify_stderr(&stderr) {
                Some(Hint::DistroNotFound) => {
                    return IpcError::distro_not_found(format!(
                        "The WSL distribution was not found: {tail}"
                    ))
                }
                Some(Hint::WslUnavailable) => {
                    return IpcError::wsl_unavailable(format!("WSL is not available: {tail}"))
                }
                Some(Hint::AgentNotInstalled) => {
                    return IpcError::agent_not_installed(format!(
                        "The EvolGit agent is not installed: {tail}"
                    ))
                }
                None => {}
            }
        }
        let what = if starting {
            "The EvolGit agent did not start"
        } else {
            "The EvolGit agent failed"
        };
        let mut message = format!("{what}: {fault}");
        if !tail.is_empty() {
            message.push_str(&format!(" (stderr: {tail})"));
        }
        IpcError::agent_failed(message)
    }
}

fn spawn_error(program: &Path, error: &io::Error) -> IpcError {
    let program = program.display();
    if error.kind() == io::ErrorKind::NotFound {
        IpcError::wsl_unavailable(format!("WSL launcher was not found: {program}"))
    } else {
        IpcError::agent_failed(format!("Could not start {program}: {error}"))
    }
}

#[derive(Deserialize)]
struct RpcError {
    code: i64,
    message: String,
    #[serde(default)]
    data: Option<Value>,
}

enum Reply {
    Result(Value),
    Error(RpcError),
}

/// Core errors (`-32000` with `data.code`) come back as the same `IpcError`;
/// anything else is the agent refusing the request.
fn map_rpc_error(error: RpcError) -> IpcError {
    let code = error
        .data
        .as_ref()
        .and_then(|data| data.get("code"))
        .and_then(Value::as_str);
    match (error.code, code) {
        (CORE_ERROR, Some(code)) => IpcError::new(code, error.message),
        _ => IpcError::agent_failed(format!(
            "The EvolGit agent rejected the request ({}): {}",
            error.code, error.message
        )),
    }
}

fn request(
    session: &Session,
    id: u64,
    method: &str,
    params: Option<Value>,
    timeout: Duration,
) -> Result<Reply, Fault> {
    let mut message = json!({ "jsonrpc": "2.0", "id": id, "method": method });
    if let Some(params) = params {
        message["params"] = params;
    }
    let mut line = message.to_string().into_bytes();
    line.push(b'\n');
    parse_reply(&session.exchange(line, timeout)?, id)
}

fn parse_reply(bytes: &[u8], id: u64) -> Result<Reply, Fault> {
    let malformed = |reason: String| Fault::Malformed(reason);
    let Value::Object(mut reply) =
        serde_json::from_slice(bytes).map_err(|error| malformed(error.to_string()))?
    else {
        return Err(malformed("the response is not a JSON object".into()));
    };
    if reply.get("jsonrpc") != Some(&json!("2.0")) {
        return Err(malformed("jsonrpc must be \"2.0\"".into()));
    }
    if reply.get("id") != Some(&Value::from(id)) {
        let got = reply.get("id").map_or("missing".into(), Value::to_string);
        return Err(malformed(format!(
            "response id {got} does not match request id {id}"
        )));
    }
    match (reply.remove("result"), reply.remove("error")) {
        (Some(result), None) => Ok(Reply::Result(result)),
        (None, Some(error)) => serde_json::from_value(error)
            .map(Reply::Error)
            .map_err(|error| malformed(error.to_string())),
        _ => Err(malformed(
            "a response has exactly one of result and error".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::Launcher;

    #[test]
    fn the_wsl_launcher_runs_the_agent_with_exec_and_no_shell() {
        let launcher = Launcher::wsl(
            "Debian 12",
            "/home/u/.local/share/evolgit/agent/0.0.0/evolgit-agent",
        );
        assert_eq!(launcher.program().to_str(), Some("wsl.exe"));
        let expected: Vec<OsString> = [
            "--distribution",
            "Debian 12",
            "--exec",
            "/home/u/.local/share/evolgit/agent/0.0.0/evolgit-agent",
            "--stdio",
        ]
        .map(Into::into)
        .into();
        assert_eq!(launcher.args(), expected.as_slice());
    }
}

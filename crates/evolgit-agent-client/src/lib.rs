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
//! Background calls (commit, clone, staging and Discard) do not hold the client while
//! they are waited for. Their `<method>/event` notifications and their
//! response go to a queue of their own, routed by the notification method, the
//! operation id and the request id the caller registered; every other call,
//! `cancel_commit` and `cancel_clone` among them, is served meanwhile. Output that
//! belongs to no operation in flight is still a violation.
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
    sync::{atomic::Ordering, mpsc, Arc, Mutex, MutexGuard, PoisonError, TryLockError},
    thread,
    time::{Duration, Instant},
};

use evolgit_wire::{
    clone::{
        AcceptHostKeyDto, CloneEventDto, CloneFinalDto, ClonePlanDto, CloneRunDto,
        CLONE_EVENT_METHOD,
    },
    commit::{
        CommitContextDto, CommitEventDto, CommitFinalDto, CommitPlanDto, CommitPreviewDto,
        COMMIT_EVENT_METHOD,
    },
    diff::{DiffSideDto, WorktreeDiffDto},
    discard::{DiscardPreviewDto, DiscardResultDto, DiscardSelectionDto, DISCARD_EVENT_METHOD},
    dto::{GitDto, PathStateDto, RepositoryDto, WorktreeDto, WorktreeStatusDto},
    error::IpcError,
    stage::{StageDirectionDto, StageEventDto, StageLockDto, StageScopeDto, STAGE_EVENT_METHOD},
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};

pub use install::{install_path_hint, AgentBundle, Installed, Installer, AGENT_VERSION};
pub use list::{list_verbose, ListOutput};
use policy::{classify_stderr, stderr_text, Backoff, Hint};
use ring::Ring;
use session::{Fault, Registration, Session, Streamed};

/// The protocol version this client speaks; `hello` must answer the same, so an
/// agent built before a change of the wire types fails the handshake with
/// `protocol_mismatch` (which asks for a reinstall) instead of failing every
/// call.
pub use evolgit_wire::AGENT_PROTOCOL_VERSION as PROTOCOL_VERSION;
/// The longest request line the agent reads (`MAX_LINE_BYTES` in its framing).
const MAX_REQUEST_LINE_BYTES: usize = 1024 * 1024;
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
    /// A new binary is on disk, but this session is still serving the old one.
    pub needs_restart: bool,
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
    needs_restart: bool,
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

/// What a started background operation (a commit, a clone) was given: its
/// notifications, its registration and the request that will be answered.
struct Pending {
    events: mpsc::Receiver<Streamed>,
    registration: Registration,
    request_id: u64,
    session: u64,
}

/// A commit that was sent to the agent and has not ended; give it to
/// [`AgentClient::wait_commit`]. Dropping it forgets the commit on the client
/// side only: the agent keeps running it until it ends or is cancelled.
pub struct RunningCommit {
    pending: Pending,
}

/// An index action sent to the agent; give it to [`AgentClient::wait_stage`].
/// Dropping it does not cancel the action.
pub struct RunningStage {
    pending: Pending,
}

/// A Discard sent to the agent; give it to [`AgentClient::wait_discard`].
/// Dropping it does not cancel the action.
pub struct RunningDiscard {
    pending: Pending,
}

/// A clone that was sent to the agent and has not ended; give it to
/// [`AgentClient::wait_clone`]. Dropping it forgets the clone on the client side
/// only: the agent keeps writing at the destination until it ends or is cancelled.
pub struct RunningClone {
    pending: Pending,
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
                needs_restart: false,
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
            needs_restart: running && inner.needs_restart,
        }
    }

    /// Record a copy over the running agent's binary without touching its session.
    pub fn mark_binary_replaced(&self) {
        let mut inner = self.lock();
        inner.needs_restart = inner.running();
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

    /// Reads the detail of a status entry. Both paths are base64 `PathDto::raw`
    /// values returned by the agent, never the lossy display strings.
    pub fn worktree_diff(
        &self,
        repository: &RepositoryHandle,
        worktree_path_raw: &str,
        side: DiffSideDto,
        path_raw: &str,
        snapshot_token: Option<&str>,
    ) -> Result<WorktreeDiffDto, IpcError> {
        self.call(
            Some(repository.session),
            "worktree_diff",
            Some(json!({
                "repositoryId": repository.id,
                "worktreePathRaw": worktree_path_raw,
                "side": side,
                "pathRaw": path_raw,
                "snapshotToken": snapshot_token,
            })),
        )
        .map(|(diff, _)| diff)
    }

    /// Sends a guarded index action. The scope contains only raw paths and,
    /// for a hunk, the index and review key from the selected diff.
    pub fn start_stage(
        &self,
        repository: &RepositoryHandle,
        worktree_path_raw: &str,
        direction: StageDirectionDto,
        scope: &StageScopeDto,
        snapshot_token: &str,
        operation_id: &str,
    ) -> Result<RunningStage, IpcError> {
        let pending = self.start_pending(
            Some(repository.session),
            "worktree_stage",
            operation_id,
            json!({
                "repositoryId": repository.id,
                "worktreePathRaw": worktree_path_raw,
                "direction": direction,
                "scope": scope,
                // Older development builds of protocol 5 deny unknown fields.
                // They must refuse rather than stage with a status-only token.
                "stageReviewToken": snapshot_token,
                "operationId": operation_id,
            }),
        )?;
        Ok(RunningStage { pending })
    }

    /// Reports lock waits, write-time collisions or bulk drift before returning
    /// the selected worktree's refreshed status or the refusal.
    pub fn wait_stage(
        &self,
        running: RunningStage,
        on_event: impl FnMut(StageEventDto),
    ) -> Result<WorktreeStatusDto, IpcError> {
        self.wait_operation(
            running.pending,
            on_event,
            None,
            "index action",
            "refresh the worktree status before trying again",
        )
    }

    /// Read the exact scope. This internal contract is not a D7 recovery capability.
    pub fn worktree_discard_preview(
        &self,
        repository: &RepositoryHandle,
        worktree_path_raw: &str,
        selection: &DiscardSelectionDto,
    ) -> Result<DiscardPreviewDto, IpcError> {
        self.call(
            Some(repository.session),
            "worktree_discard_preview",
            Some(json!({
                "repositoryId": repository.id,
                "worktreePathRaw": worktree_path_raw,
                "selection": selection,
            })),
        )
        .map(|(preview, _)| preview)
    }

    /// Confirm only a previously reviewed selection. No command or patch is sent.
    pub fn start_discard(
        &self,
        repository: &RepositoryHandle,
        worktree_path_raw: &str,
        selection: &DiscardSelectionDto,
        review: &str,
        operation_id: &str,
    ) -> Result<RunningDiscard, IpcError> {
        let pending = self.start_pending(
            Some(repository.session),
            "worktree_discard",
            operation_id,
            json!({
                "repositoryId": repository.id,
                "worktreePathRaw": worktree_path_raw,
                "selection": selection,
                "review": review,
                "operationId": operation_id,
            }),
        )?;
        Ok(RunningDiscard { pending })
    }

    pub fn wait_discard(
        &self,
        running: RunningDiscard,
        on_lock: impl FnMut(StageLockDto),
    ) -> Result<DiscardResultDto, IpcError> {
        self.wait_operation(
            running.pending,
            on_lock,
            None,
            "discard action",
            "refresh the worktree and review what changed before trying again",
        )
    }

    pub fn close_repository(&self, repository: &RepositoryHandle) -> Result<(), IpcError> {
        self.call::<()>(
            Some(repository.session),
            "close_repository",
            Some(json!({ "repositoryId": repository.id })),
        )
        .map(|_| ())
    }

    /// What the commit editor shows for a worktree; the snapshot token in it is
    /// the agent's, opaque to the app.
    pub fn commit_context(
        &self,
        repository: &RepositoryHandle,
        worktree_path_raw: &str,
    ) -> Result<CommitContextDto, IpcError> {
        self.call(
            Some(repository.session),
            "commit_context",
            Some(json!({ "repositoryId": repository.id, "worktreePathRaw": worktree_path_raw })),
        )
        .map(|(context, _)| context)
    }

    /// The command and message a commit would use, for display only.
    pub fn commit_preview(
        &self,
        repository: &RepositoryHandle,
        worktree_path_raw: &str,
        plan: &CommitPlanDto,
    ) -> Result<CommitPreviewDto, IpcError> {
        self.call(
            Some(repository.session),
            "commit_preview",
            Some(json!({
                "repositoryId": repository.id,
                "worktreePathRaw": worktree_path_raw,
                "plan": plan,
            })),
        )
        .map(|(preview, _)| preview)
    }

    /// Sends the `commit` request and returns at once; [`wait_commit`](Self::wait_commit)
    /// follows it to its end. `operation_id` is the caller's own, unique among the
    /// commits running on this client; `snapshot_token` is the agent's.
    pub fn start_commit(
        &self,
        repository: &RepositoryHandle,
        worktree_path_raw: &str,
        plan: &CommitPlanDto,
        snapshot_token: &str,
        operation_id: &str,
    ) -> Result<RunningCommit, IpcError> {
        let pending = self.start_pending(
            Some(repository.session),
            "commit",
            operation_id,
            json!({
                "repositoryId": repository.id,
                "worktreePathRaw": worktree_path_raw,
                "plan": plan,
                "snapshotToken": snapshot_token,
                "operationId": operation_id,
            }),
        )?;
        Ok(RunningCommit { pending })
    }

    /// Waits for a started commit, handing each output and lock event to
    /// `on_event` in order, and returns how it ended. There is no time limit:
    /// the wait ends with the agent's response, with the agent's refusal (an
    /// `Err` with its stable code) or when the session dies (`agent_failed`,
    /// outcome unknown). Holds no lock, so other calls are served meanwhile.
    pub fn wait_commit(
        &self,
        running: RunningCommit,
        on_event: impl FnMut(CommitEventDto),
    ) -> Result<CommitFinalDto, IpcError> {
        self.wait_operation(
            running.pending,
            on_event,
            Some(|bytes| CommitEventDto::OutputCapped { limit_bytes: bytes }),
            "commit",
            "check the repository's history before committing again",
        )
    }

    /// Asks the agent to stop a running commit. Unlike the commit, this call has
    /// the request timeout: an agent that does not answer it is killed.
    pub fn cancel_commit(
        &self,
        repository: &RepositoryHandle,
        operation_id: &str,
    ) -> Result<(), IpcError> {
        self.call::<()>(
            Some(repository.session),
            "cancel_commit",
            Some(json!({ "operationId": operation_id })),
        )
        .map(|_| ())
        .map_err(|error| {
            // A handle of an earlier session cannot have a commit running.
            if error.code == "unknown_repository" {
                IpcError::unknown_operation()
            } else {
                error
            }
        })
    }

    /// Sends the `clone` request and returns at once; [`wait_clone`](Self::wait_clone)
    /// follows it to its end. `operation_id` is the caller's own, unique among the
    /// clones running on this client. A clone belongs to the environment the agent
    /// runs in, not to a repository handle.
    pub fn start_clone(
        &self,
        plan: &ClonePlanDto,
        operation_id: &str,
    ) -> Result<RunningClone, IpcError> {
        let pending = self.start_pending(
            None,
            "clone",
            operation_id,
            json!({ "plan": plan, "operationId": operation_id }),
        )?;
        Ok(RunningClone { pending })
    }

    /// Waits for a started clone, handing each output and phase event to
    /// `on_event` in order, and returns how it ended. There is no time limit: a
    /// clone of a large repository takes as long as it takes, and only
    /// [`cancel_clone`](Self::cancel_clone) or the session dying ends the wait. A
    /// session that dies says so, and that what it left at the destination is
    /// unknown. Holds no lock, so Cancel and every other call are served meanwhile.
    pub fn wait_clone(
        &self,
        running: RunningClone,
        on_event: impl FnMut(CloneEventDto),
    ) -> Result<CloneRunDto, IpcError> {
        self.wait_operation(
            running.pending,
            on_event,
            Some(|bytes| CloneEventDto::OutputCapped { limit_bytes: bytes }),
            "clone",
            "check the destination folder before cloning again",
        )
    }

    /// Asks the agent to stop a running clone; its outcome arrives as the answer
    /// to `clone`. Has the request timeout, like every other call.
    pub fn cancel_clone(&self, operation_id: &str) -> Result<(), IpcError> {
        self.call::<()>(
            None,
            "cancel_clone",
            Some(json!({ "operationId": operation_id })),
        )
        .map(|_| ())
    }

    /// Accepts one host key in the environment the agent runs in: exactly the key
    /// type and fingerprint the screen showed, for the host and port it named. The
    /// agent appends it to that environment's own `known_hosts`, and answers what
    /// it did (written, already known, or why nothing was written).
    pub fn accept_host_key(
        &self,
        host: &str,
        port: u16,
        key_type: &str,
        fingerprint_sha256: &str,
    ) -> Result<AcceptHostKeyDto, IpcError> {
        self.call(
            None,
            "accept_host_key",
            Some(json!({
                "host": host,
                "port": port,
                "keyType": key_type,
                "fingerprintSha256": fingerprint_sha256,
            })),
        )
        .map(|(accepted, _)| accepted)
    }

    /// What is at `path` in the environment the agent runs in: a folder, a file, or
    /// nothing. Read only, and no repository is opened.
    pub fn path_state(&self, path: &str) -> Result<PathStateDto, IpcError> {
        self.call(None, "path_state", Some(json!({ "path": path })))
            .map(|(state, _)| state)
    }

    /// Sends one background request and registers it, so that its notifications and
    /// its answer go to the returned queue. `method` is both the request and the
    /// name of the notification it streams (`<method>/event`).
    fn start_pending(
        &self,
        bound_to: Option<u64>,
        method: &'static str,
        operation_id: &str,
        params: Value,
    ) -> Result<Pending, IpcError> {
        let mut inner = self.lock_within(self.request_timeout).ok_or_else(|| {
            IpcError::agent_failed(format!(
                "The EvolGit agent timed out: the request waited {:?} for another one to finish",
                self.request_timeout
            ))
        })?;
        if let Some(session) = bound_to {
            if inner.session != session || !inner.running() {
                return Err(IpcError::unknown_repository());
            }
        }
        self.start(&mut inner)?;
        inner.last_id += 1;
        let request_id = inner.last_id;
        let session = inner.session;
        let State::Ready(running) = &inner.state else {
            return Err(IpcError::agent_failed("The EvolGit agent is not running"));
        };
        let line = request_line(request_id, method, Some(params))?;
        let notification = match method {
            "commit" => COMMIT_EVENT_METHOD,
            "clone" => CLONE_EVENT_METHOD,
            "worktree_stage" => STAGE_EVENT_METHOD,
            "worktree_discard" => DISCARD_EVENT_METHOD,
            other => {
                return Err(IpcError::new(
                    "internal_error",
                    format!("{other} is not a background method of this client"),
                ))
            }
        };
        match running.start_operation(notification, operation_id, request_id, line) {
            Ok(Some((events, registration))) => Ok(Pending {
                events,
                registration,
                request_id,
                session,
            }),
            Ok(None) => Err(IpcError::new(
                "internal_error",
                format!("An operation with the operation id {operation_id} is already running"),
            )),
            Err(fault) => Err(self.fail(&mut inner, fault)),
        }
    }

    /// Waits for a started operation, handing each of its events to `on_event` in
    /// order, and returns its final answer. `capped` is the event a caller that fell
    /// behind is told about; `what` and `then` describe it when the session dies
    /// before the answer arrives.
    fn wait_operation<T, R>(
        &self,
        pending: Pending,
        mut on_event: impl FnMut(T),
        capped: Option<fn(usize) -> T>,
        what: &str,
        then: &str,
    ) -> Result<R, IpcError>
    where
        T: OperationEvent + DeserializeOwned,
        R: FinalAnswer + DeserializeOwned,
    {
        let Pending {
            events,
            registration,
            request_id,
            session,
        } = pending;
        let mut sent = 0;
        let fault = loop {
            match events.recv() {
                Ok(Streamed::Event(line, counted)) => {
                    if counted {
                        registration.backlog.0.fetch_sub(1, Ordering::SeqCst);
                    }
                    match parse_operation_event::<T>(&line, &registration.operation_id) {
                        Ok(event) => {
                            sent += event.output_bytes();
                            on_event(event);
                        }
                        Err(fault) => break fault,
                    }
                }
                Ok(Streamed::Final(Ok(line))) => {
                    // Output the client had to drop because the caller fell behind.
                    let gap = registration.backlog.1.load(Ordering::SeqCst) > 0;
                    drop(registration);
                    if let Some(capped) = capped.filter(|_| gap) {
                        on_event(capped(sent));
                    }
                    return match parse_reply(&line, request_id) {
                        Ok(Reply::Result(value)) => match serde_json::from_value(value) {
                            Ok(mut result) => {
                                if gap {
                                    FinalAnswer::mark_output_truncated(&mut result);
                                }
                                self.record_success(session);
                                Ok(result)
                            }
                            Err(error) => Err(self.operation_fault(
                                session,
                                Fault::Malformed(format!("unexpected result for {what}: {error}")),
                                what,
                                then,
                            )),
                        },
                        // The agent answered: the process is healthy even if it refused.
                        Ok(Reply::Error(error)) => {
                            self.record_success(session);
                            Err(map_rpc_error(error))
                        }
                        Err(fault) => Err(self.operation_fault(session, fault, what, then)),
                    };
                }
                Ok(Streamed::Final(Err(fault))) => break fault,
                Err(mpsc::RecvError) => break Fault::Closed,
            }
        };
        drop(registration);
        Err(self.operation_fault(session, fault, what, then))
    }

    fn record_success(&self, session: u64) {
        let mut inner = self.lock();
        if inner.session == session {
            inner.backoff.record_success();
        }
    }

    /// A transport failure while an operation was pending. The session is failed
    /// unless it was already replaced; either way the outcome is unknown and the
    /// message says so, in the terms of the operation that was running.
    fn operation_fault(&self, session: u64, fault: Fault, what: &str, then: &str) -> IpcError {
        let mut inner = self.lock();
        let error = if inner.session == session && matches!(inner.state, State::Ready(_)) {
            self.fail(&mut inner, fault)
        } else {
            IpcError::agent_failed(format!("The EvolGit agent failed: {fault}"))
        };
        IpcError::new(
            &error.code,
            format!(
                "{}; the {what} was running, so its outcome is unknown: {then}",
                error.message
            ),
        )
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
        let line = request_line(id, method, params)?;
        match request(running, id, line, timeout) {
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
                inner.needs_restart = false;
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
        let hello = request_line(inner.last_id, "hello", None)?;
        match request(&session, inner.last_id, hello, self.start_timeout) {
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

/// The one place a request line is made, so that none goes out longer than the
/// agent reads. It refuses a longer line with a parse error that names no request,
/// which would end the session (and leave a commit pending on it waiting): a long
/// request is refused here, before it is sent, and nothing else is affected.
fn request_line(id: u64, method: &str, params: Option<Value>) -> Result<Vec<u8>, IpcError> {
    let mut message = json!({ "jsonrpc": "2.0", "id": id, "method": method });
    if let Some(params) = params {
        message["params"] = params;
    }
    let mut line = message.to_string().into_bytes();
    if line.len() > MAX_REQUEST_LINE_BYTES {
        return Err(IpcError::invalid_commit_plan(format!(
            "The request is larger than the {MAX_REQUEST_LINE_BYTES} bytes the agent accepts"
        )));
    }
    line.push(b'\n');
    Ok(line)
}

fn request(session: &Session, id: u64, line: Vec<u8>, timeout: Duration) -> Result<Reply, Fault> {
    parse_reply(&session.exchange(id, line, timeout)?, id)
}

/// One event of a running operation, as the client counts it: the bytes of an
/// output event are what a caller that fell behind is told about.
trait OperationEvent {
    fn output_bytes(&self) -> usize;
}

impl OperationEvent for CommitEventDto {
    fn output_bytes(&self) -> usize {
        match self {
            Self::Output { text, .. } => text.len(),
            _ => 0,
        }
    }
}

impl OperationEvent for CloneEventDto {
    fn output_bytes(&self) -> usize {
        match self {
            Self::Output { text, .. } => text.len(),
            _ => 0,
        }
    }
}

impl OperationEvent for StageEventDto {
    fn output_bytes(&self) -> usize {
        0
    }
}

impl OperationEvent for StageLockDto {
    fn output_bytes(&self) -> usize {
        0
    }
}

/// A final answer whose retained output can be marked as incomplete, because the
/// client had to drop events its caller never took.
trait FinalAnswer {
    fn mark_output_truncated(&mut self);
}

impl FinalAnswer for WorktreeStatusDto {
    fn mark_output_truncated(&mut self) {
        // Staging emits only lock events; there is no output to truncate.
    }
}

impl FinalAnswer for DiscardResultDto {
    fn mark_output_truncated(&mut self) {
        // Discard emits only lock events; there is no output to truncate.
    }
}

impl FinalAnswer for CommitFinalDto {
    fn mark_output_truncated(&mut self) {
        if let Self::Failed { output, .. } = self {
            output.truncated = true;
        }
    }
}

impl FinalAnswer for CloneFinalDto {
    fn mark_output_truncated(&mut self) {
        if let Self::Failed { output, .. } = self {
            output.truncated = true;
        }
    }
}

impl FinalAnswer for CloneRunDto {
    fn mark_output_truncated(&mut self) {
        if let Self::Failed { output, .. } = self {
            output.truncated = true;
        }
    }
}

/// The event of a notification line routed to `operation_id`, for the method it
/// was routed by. A "finished" outcome must be the response to the request,
/// never a notification.
fn parse_operation_event<T: DeserializeOwned>(line: &[u8], operation_id: &str) -> Result<T, Fault> {
    #[derive(Deserialize)]
    struct Line {
        params: Params,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Params {
        operation_id: String,
        #[serde(flatten)]
        event: Value,
    }
    let Line { params } = serde_json::from_slice(line)
        .map_err(|error| Fault::Malformed(format!("invalid operation event: {error}")))?;
    if params.operation_id != operation_id
        || params.event.get("event").and_then(Value::as_str) == Some("finished")
    {
        return Err(Fault::Malformed(
            "an event does not belong to its operation".into(),
        ));
    }
    serde_json::from_value(params.event)
        .map_err(|error| Fault::Malformed(format!("invalid operation event: {error}")))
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

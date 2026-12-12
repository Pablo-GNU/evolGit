//! The commit editor's operations over IPC, native route. Everything the UI
//! sends is checked again here; the core owns Git and the write guard.
//!
//! A snapshot token names the HEAD and staged set `commit_context` read; it
//! lives only here, so an unknown, forged or foreign token is refused before
//! anything runs. A commit runs on its own thread, one per repository, and
//! reports through a sink (a Tauri channel in the app, a queue in tests):
//! output events in order, then `Finished` last. The repository is free again
//! before `Finished` is sent, so the UI may start the next commit from it.
//!
//! A repository of an enabled WSL distribution goes through that distribution's
//! agent with the same contract: the agent runs the same core code, the app
//! keeps its own snapshot tokens (each maps to the agent's) and its own
//! write guard, and the agent's notifications reach the same sink. The
//! guarded staging path uses the same snapshot registry and write slot.
//! Discard has its own core review and uses the same write slot.
//! Windows Git is never run on a WSL path.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{atomic::AtomicU64, atomic::Ordering, Arc, Mutex, MutexGuard},
    thread,
};

use evolgit_agent_client::{AgentClient, RepositoryHandle};
use evolgit_core::{CoreError, LocationKind, Repository, WriteSnapshot};
use evolgit_git::{path::GitPath, CancelToken};
use evolgit_wire::{
    discard::DiscardResultDto,
    input::decode_worktree_path,
    stage::{unknown_stage_snapshot, StageEventDto, StageLockDto},
};

use super::{
    dto::{
        CommitContextDto, CommitEventDto, CommitFinalDto, CommitPlanDto, CommitPreviewDto,
        CommitStartedDto, OutputRelay, WorktreeStatusDto,
    },
    error::IpcError,
    handlers::{AppState, Entry, Handle},
    worktree::{WorktreeDiscardRequest, WorktreeStageRequest},
};

/// What a token stands for: the snapshot itself (native), or the token the
/// agent issued for it (WSL), which is never shown to the UI.
#[derive(Clone)]
pub(super) enum Reviewed {
    Native(WriteSnapshot),
    Agent(String),
}

struct Snapshot {
    repository_id: String,
    worktree: GitPath,
    snapshot: Reviewed,
}

/// The number in an agent token (`s<number>`, growing with every read), 0 if it has none.
fn sequence(agent_token: &str) -> u64 {
    agent_token
        .strip_prefix('s')
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// Reads of a worktree that may be overtaken before they register, one after another.
const CONTEXT_ATTEMPTS: usize = 3;

/// How a running commit is stopped.
#[derive(Clone)]
enum Cancel {
    Native(CancelToken),
    Agent {
        client: Arc<AgentClient>,
        remote: RepositoryHandle,
    },
    /// A worktree action holds the same slot but has no cancellation command.
    WorktreeAction,
}

struct Operation {
    /// The repository's identity (see [`repository_identity`]), not the open handle.
    repository: PathBuf,
    cancel: Cancel,
}

#[derive(Default)]
struct Registry {
    /// By token. A new review of a worktree replaces its older token.
    snapshots: HashMap<String, Snapshot>,
    operations: HashMap<String, Operation>,
}

// Core's destructive test engine is not available to the app. An inert
// native executor lets app tests enter the real routing and event plumbing.
#[cfg(test)]
type TestDiscardExecutor = fn(
    &Repository,
    &GitPath,
    &evolgit_core::DiscardRequest,
    &str,
    &mut dyn FnMut(evolgit_core::LockAttempt, &Path),
) -> Result<evolgit_core::DiscardResult, CoreError>;

#[derive(Default)]
pub struct CommitState {
    registry: Mutex<Registry>,
    next_operation: AtomicU64,
    /// Tests: runs after the agent answered a context read and before the app
    /// registers it, so that overlapping reads can be held apart.
    #[cfg(test)]
    pub(super) after_read: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Tests opt in per state. The WSL branch still uses the normal agent client.
    #[cfg(test)]
    pub(super) discard_executor_for_test: Option<TestDiscardExecutor>,
}

impl CommitState {
    fn registry(&self) -> Result<MutexGuard<'_, Registry>, IpcError> {
        self.registry
            .lock()
            .map_err(|_| IpcError::new("internal_error", "Commit state is unavailable"))
    }

    /// Registers `snapshot` only while `still_open` says the repository handle exists, checked under
    /// the registry lock. `close_repository` drops the handle first and then forgets the repository's
    /// snapshots under the same lock, so a read that finished after the close can never leave one behind.
    /// `None`: an agent token older than the one this worktree already has, which
    /// the agent invalidated when it issued the newer one. Reads of one worktree can
    /// be registered out of order; the mapping never goes back to an older read.
    pub(super) fn remember(
        &self,
        repository_id: &str,
        worktree: GitPath,
        snapshot: Reviewed,
        still_open: impl FnOnce() -> Result<(), IpcError>,
    ) -> Result<Option<String>, IpcError> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|error| {
            IpcError::new(
                "internal_error",
                format!("Could not create a snapshot token: {error}"),
            )
        })?;
        let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut registry = self.registry()?;
        still_open()?;
        let same =
            |known: &Snapshot| known.repository_id == repository_id && known.worktree == worktree;
        let newer = registry
            .snapshots
            .values()
            .any(|known| match (&known.snapshot, &snapshot) {
                (Reviewed::Agent(have), Reviewed::Agent(new)) => {
                    same(known) && sequence(have) > sequence(new)
                }
                _ => false,
            });
        if newer {
            return Ok(None);
        }
        registry.snapshots.retain(|_, known| !same(known));
        registry.snapshots.insert(
            token.clone(),
            Snapshot {
                repository_id: repository_id.into(),
                worktree,
                snapshot,
            },
        );
        Ok(Some(token))
    }

    /// The snapshot `token` names, only for the repository and worktree it was read for.
    pub(super) fn snapshot(
        &self,
        token: &str,
        repository_id: &str,
        worktree: &GitPath,
        unknown: fn() -> IpcError,
    ) -> Result<Reviewed, IpcError> {
        self.registry()?
            .snapshots
            .get(token)
            .filter(|known| known.repository_id == repository_id && known.worktree == *worktree)
            .map(|known| known.snapshot.clone())
            .ok_or_else(unknown)
    }

    /// Reserve the same repository-wide slot for Commit and working-tree actions.
    fn begin(&self, repository: &Path, cancel: Cancel) -> Result<String, IpcError> {
        let mut registry = self.registry()?;
        if let Some(operation) = registry
            .operations
            .values()
            .find(|operation| operation.repository == repository)
        {
            return if matches!(cancel, Cancel::WorktreeAction)
                || matches!(operation.cancel, Cancel::WorktreeAction)
            {
                Err(CoreError::WriteBusy.into())
            } else {
                Err(IpcError::commit_busy())
            };
        }
        let id = format!(
            "op{}",
            self.next_operation.fetch_add(1, Ordering::Relaxed) + 1
        );
        registry.operations.insert(
            id.clone(),
            Operation {
                repository: repository.into(),
                cancel,
            },
        );
        Ok(id)
    }

    fn finish(&self, operation_id: &str) {
        // Poisoning cannot leave a plain map half-updated; free the repository regardless.
        let mut registry = self
            .registry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        registry.operations.remove(operation_id);
    }

    pub(super) fn forget_repository(&self, repository_id: &str) -> Result<(), IpcError> {
        self.registry()?
            .snapshots
            .retain(|_, known| known.repository_id != repository_id);
        Ok(())
    }
}

/// Releases the repository's write slot even when the operation fails.
struct Running {
    state: Arc<AppState>,
    operation_id: String,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.state.commits.finish(&self.operation_id);
    }
}

/// What "the same repository" means for one write at a time: the canonical
/// common Git directory. Opening a repository twice, or opening one of its
/// linked worktrees, names the same directory, and refs and objects are shared
/// there; open handles (`r1`, `r2`) would not tell.
fn repository_identity(repository: &Repository) -> PathBuf {
    let common = repository.common_dir.to_path_buf();
    match common {
        Ok(path) => fs::canonicalize(&path).unwrap_or(path),
        Err(_) => repository.common_dir.to_string_lossy().into_owned().into(),
    }
}

/// The repository's identity on the WSL route: the distribution and the common
/// Git directory the agent reported, which Git has already made absolute.
fn wsl_identity(distro: &str, common_dir: &str) -> PathBuf {
    format!("wsl:{}:{common_dir}", distro.to_ascii_lowercase()).into()
}

/// Who serves a worktree action. A path of a WSL distribution that is not
/// enabled has no agent, and Windows Git is never run on it instead.
pub(super) enum Served {
    Native(Repository),
    Wsl {
        client: Arc<AgentClient>,
        remote: RepositoryHandle,
        identity: PathBuf,
    },
}

pub(super) fn served(entry: Entry) -> Result<Served, IpcError> {
    match entry.handle {
        Handle::Native(repository)
            if matches!(repository.location, LocationKind::WslUnc { .. }) =>
        {
            Err(IpcError::wsl_commit_unavailable())
        }
        Handle::Native(repository) => Ok(Served::Native(repository)),
        // The identity is the distribution and the common Git directory the agent
        // reported, which Git has already made absolute.
        Handle::Wsl {
            distro,
            client,
            remote,
        } => Ok(Served::Wsl {
            client,
            remote,
            identity: wsl_identity(&distro, &entry.dto.common_dir.raw),
        }),
    }
}

pub fn commit_context(
    state: &AppState,
    repository_id: String,
    worktree_path_raw: String,
) -> Result<CommitContextDto, IpcError> {
    let path = decode_worktree_path(&worktree_path_raw)?;
    let still_open = || state.repository(&repository_id).map(|_| ());
    match served(state.repository(&repository_id)?)? {
        Served::Native(repository) => {
            let context = state.service.commit_context(&repository, &path)?;
            let token = state.commits.remember(
                &repository_id,
                path,
                Reviewed::Native(context.snapshot.clone()),
                still_open,
            )?;
            Ok(CommitContextDto::new(
                context,
                token.ok_or_else(IpcError::unknown_snapshot)?,
            ))
        }
        Served::Wsl { client, remote, .. } => {
            // A read that registers after a newer one of the same worktree has an
            // invalidated agent token; it reads again, so the UI always holds the token
            // of its own latest read.
            for _ in 0..CONTEXT_ATTEMPTS {
                let mut context = client.commit_context(&remote, &worktree_path_raw)?;
                #[cfg(test)]
                {
                    let hook = state
                        .commits
                        .after_read
                        .lock()
                        .ok()
                        .and_then(|hook| hook.clone());
                    hook.iter().for_each(|hook| hook());
                }
                // The agent's token stays here; the UI gets the app's own.
                let agent_token = std::mem::take(&mut context.snapshot_token);
                let reviewed = Reviewed::Agent(agent_token);
                let remembered =
                    state
                        .commits
                        .remember(&repository_id, path.clone(), reviewed, still_open)?;
                if let Some(token) = remembered {
                    context.snapshot_token = token;
                    return Ok(context);
                }
            }
            Err(IpcError::unknown_snapshot())
        }
    }
}

pub fn commit_preview(
    state: &AppState,
    repository_id: String,
    worktree_path_raw: String,
    plan: CommitPlanDto,
) -> Result<CommitPreviewDto, IpcError> {
    let path = decode_worktree_path(&worktree_path_raw)?;
    let served = served(state.repository(&repository_id)?)?;
    let typed = plan.to_plan()?;
    match served {
        Served::Native(repository) => Ok(state
            .service
            .commit_preview(&repository, &path, &typed)?
            .into()),
        Served::Wsl { client, remote, .. } => {
            client.commit_preview(&remote, &worktree_path_raw, &plan)
        }
    }
}

/// Starts the commit and returns at once. Refused here, before anything runs:
/// a plan that is not valid, a token that does not name a review of this
/// worktree, and a repository that already has a commit running. What the
/// write guard finds (identity, lock, drift) arrives as the final event.
pub fn commit(
    state: &Arc<AppState>,
    repository_id: String,
    worktree_path_raw: String,
    plan: CommitPlanDto,
    snapshot_token: String,
    sink: impl Fn(CommitEventDto) + Send + 'static,
) -> Result<CommitStartedDto, IpcError> {
    let path = decode_worktree_path(&worktree_path_raw)?;
    let served = served(state.repository(&repository_id)?)?;
    let typed = plan.to_plan()?;
    let reviewed = state.commits.snapshot(
        &snapshot_token,
        &repository_id,
        &path,
        IpcError::unknown_snapshot,
    )?;
    match (served, reviewed) {
        (Served::Native(repository), Reviewed::Native(snapshot)) => {
            let cancel = CancelToken::new();
            let operation_id = state.commits.begin(
                &repository_identity(&repository),
                Cancel::Native(cancel.clone()),
            )?;
            let running = Running {
                state: Arc::clone(state),
                operation_id: operation_id.clone(),
            };
            spawn(operation_id, move || {
                let mut relay = OutputRelay::new();
                let result = running.state.service.commit_with_events(
                    &repository,
                    &path,
                    &typed,
                    &snapshot,
                    &cancel,
                    |event| relay.event(event).into_iter().for_each(&sink),
                );
                relay.finish().into_iter().for_each(&sink);
                let result = match result {
                    Ok(report) => CommitFinalDto::from_report(report),
                    Err(error) => CommitFinalDto::from_error(error),
                };
                drop(running);
                sink(CommitEventDto::Finished { result });
            })
        }
        (
            Served::Wsl {
                client,
                remote,
                identity,
            },
            Reviewed::Agent(agent_token),
        ) => {
            let cancel = Cancel::Agent {
                client: Arc::clone(&client),
                remote: remote.clone(),
            };
            let operation_id = state.commits.begin(&identity, cancel)?;
            let running = Running {
                state: Arc::clone(state),
                operation_id: operation_id.clone(),
            };
            // The request is on its way to the agent before this returns, so a Cancel
            // that follows is read after it.
            let remote_commit = client.start_commit(
                &remote,
                &worktree_path_raw,
                &plan,
                &agent_token,
                &operation_id,
            )?;
            let started = spawn(operation_id.clone(), {
                let client = Arc::clone(&client);
                move || {
                    let result = client.wait_commit(remote_commit, &sink);
                    let result = result.unwrap_or_else(CommitFinalDto::from_ipc_error);
                    drop(running);
                    sink(CommitEventDto::Finished { result });
                }
            });
            if started.is_err() {
                // Nobody will wait for it: stop what the agent started (best effort).
                let _ = client.cancel_commit(&remote, &operation_id);
            }
            started
        }
        // A token is issued by the route that serves its repository.
        _ => Err(IpcError::unknown_snapshot()),
    }
}

/// Apply a reviewed index action. The invoke answers with refreshed status
/// (or a refusal); lock and bulk drift events travel over the channel.
pub fn worktree_stage(
    state: &Arc<AppState>,
    request: WorktreeStageRequest,
    mut sink: impl FnMut(StageEventDto),
) -> Result<WorktreeStatusDto, IpcError> {
    let WorktreeStageRequest {
        repository_id,
        worktree_path_raw,
        direction,
        scope,
        snapshot_token,
    } = request;
    let path = decode_worktree_path(&worktree_path_raw)?;
    let typed = scope.clone().to_scope()?;
    let served = served(state.repository(&repository_id)?)?;
    let reviewed = state.commits.snapshot(
        &snapshot_token,
        &repository_id,
        &path,
        unknown_stage_snapshot,
    )?;
    let running = begin_worktree_action(state, &served)?;
    match (served, reviewed) {
        (Served::Native(repository), Reviewed::Native(snapshot)) => Ok(state
            .service
            .worktree_stage(
                &repository,
                &path,
                direction.into(),
                &typed,
                &snapshot,
                |event| {
                    sink(event.into());
                },
            )?
            .into()),
        (Served::Wsl { client, remote, .. }, Reviewed::Agent(agent_token)) => {
            let stage = client.start_stage(
                &remote,
                &worktree_path_raw,
                direction,
                &scope,
                &agent_token,
                &running.operation_id,
            )?;
            client.wait_stage(stage, sink)
        }
        _ => Err(unknown_stage_snapshot()),
    }
}

/// D7: gate both routes before touching the reviewed target, reserving a write
/// slot or asking an agent to start. The executor still validates its own
/// review against the typed selection and current bytes before any write.
pub fn worktree_discard(
    state: &Arc<AppState>,
    request: WorktreeDiscardRequest,
    mut sink: impl FnMut(StageLockDto),
) -> Result<DiscardResultDto, IpcError> {
    let recovery = state.service.require_discard_recovery();
    #[cfg(test)]
    let recovery = recovery.or_else(|error| {
        state
            .commits
            .discard_executor_for_test
            .map(|_| ())
            .ok_or(error)
    });
    recovery?;
    let WorktreeDiscardRequest {
        repository_id,
        worktree_path_raw,
        selection,
        review,
    } = request;
    let path = decode_worktree_path(&worktree_path_raw)?;
    let typed = selection.clone().to_request()?;
    let served = served(state.repository(&repository_id)?)?;
    let running = begin_worktree_action(state, &served)?;
    match served {
        Served::Native(repository) => {
            let on_lock = |attempt: evolgit_core::LockAttempt, path: &Path| {
                sink(StageLockDto {
                    attempt: attempt.attempt,
                    max: attempt.max,
                    path: path.to_string_lossy().into_owned(),
                });
            };
            #[cfg(test)]
            let mut on_lock = on_lock;
            #[cfg(test)]
            if let Some(execute) = state.commits.discard_executor_for_test {
                return Ok(execute(&repository, &path, &typed, &review, &mut on_lock)?.into());
            }
            Ok(state
                .service
                .worktree_discard(&repository, &path, &typed, &review, on_lock)?
                .into())
        }
        Served::Wsl { client, remote, .. } => {
            let discard = client.start_discard(
                &remote,
                &worktree_path_raw,
                &selection,
                &review,
                &running.operation_id,
            )?;
            client.wait_discard(discard, sink)
        }
    }
}

fn begin_worktree_action(state: &Arc<AppState>, served: &Served) -> Result<Running, IpcError> {
    let identity = match served {
        Served::Native(repository) => repository_identity(repository),
        Served::Wsl { identity, .. } => identity.clone(),
    };
    Ok(Running {
        state: Arc::clone(state),
        operation_id: state.commits.begin(&identity, Cancel::WorktreeAction)?,
    })
}

/// Runs a commit's thread and answers with its operation id.
fn spawn(
    operation_id: String,
    work: impl FnOnce() + Send + 'static,
) -> Result<CommitStartedDto, IpcError> {
    thread::Builder::new()
        .name(format!("evolgit-commit-{operation_id}"))
        .spawn(work)
        .map_err(|error| {
            IpcError::new(
                "internal_error",
                format!("Could not start the commit: {error}"),
            )
        })?;
    Ok(CommitStartedDto { operation_id })
}

/// Asks the running commit to stop; its outcome arrives as its final event.
pub fn cancel_commit(state: &AppState, operation_id: String) -> Result<(), IpcError> {
    // Not under the registry lock: asking the agent waits for its answer.
    let cancel = state
        .commits
        .registry()?
        .operations
        .get(&operation_id)
        .map(|operation| operation.cancel.clone())
        .ok_or_else(IpcError::unknown_operation)?;
    match cancel {
        Cancel::Native(token) => {
            token.cancel();
            Ok(())
        }
        Cancel::Agent { client, remote } => client.cancel_commit(&remote, &operation_id),
        Cancel::WorktreeAction => Err(IpcError::unknown_operation()),
    }
}

//! The clone and host-key operations over IPC, native route (`T7`). Everything the
//! UI sends is checked again here; the core owns Git, the destination rules, the
//! host-key check and the write of `known_hosts`.
//!
//! A clone runs on its own thread and reports through a sink (a Tauri channel in
//! the app, a queue in tests): output and phases in order, then `Finished` last.
//! The destination is free again before `Finished` is sent, so the UI may retry
//! from that event. Only a finished clone is opened as a repository, through the
//! same registry path as `open_repository`, and recorded in the Recent list
//! (`D5`): nothing else calls a directory a repository.
//!
//! The destination path decides the environment, never a dropdown (`T7`): a
//! `\\wsl.localhost\<distro>\…` destination needs that distribution's agent, which
//! `T8` adds, so it is refused with a stable code until then. Windows Git is never
//! run on a WSL path.
//!
//! Accepting a host key is the only write outside app data, so it carries exactly
//! what the screen showed (the key type and fingerprint the app itself found) and
//! the core re-fetches the key before appending it (`D11`): a fingerprint that is
//! not presented now, or a host whose known key changed, writes nothing.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    thread,
};

use evolgit_core::{classify_location_on, parse_input_path, route_location_on, Host, LocationKind};
use evolgit_git::{AcceptedKey, CancelToken, CloneOutcome, ClonePlan, CloneStatus, SshRemote};
use evolgit_wire::{
    clone::{
        AcceptHostKeyDto, CloneEventDto, CloneEventRelay, CloneFinalDto, ClonePlanDto,
        CloneStartedDto,
    },
    dto::PathDto,
    environments::EnvironmentDto,
    error::IpcError,
};

use super::handlers::{self, AppState};

/// How a running clone is stopped.
struct Operation {
    /// The destination it owns while it runs (see [`destination_identity`]).
    destination: PathBuf,
    cancel: CancelToken,
}

#[derive(Default)]
struct Registry {
    operations: HashMap<String, Operation>,
}

/// The clones that are running: one per destination at a time (`T7`).
#[derive(Default)]
pub struct CloneState {
    registry: Mutex<Registry>,
    next_operation: AtomicU64,
}

impl CloneState {
    fn registry(&self) -> Result<MutexGuard<'_, Registry>, IpcError> {
        self.registry
            .lock()
            .map_err(|_| IpcError::new("internal_error", "Clone state is unavailable"))
    }

    /// Registers a clone of `destination` unless one is already running there.
    fn begin(&self, destination: &Path, cancel: CancelToken) -> Result<String, IpcError> {
        let mut registry = self.registry()?;
        if registry
            .operations
            .values()
            .any(|operation| operation.destination == *destination)
        {
            return Err(IpcError::clone_busy());
        }
        let id = format!(
            "op{}",
            self.next_operation.fetch_add(1, Ordering::Relaxed) + 1
        );
        registry.operations.insert(
            id.clone(),
            Operation {
                destination: destination.to_path_buf(),
                cancel,
            },
        );
        Ok(id)
    }

    fn finish(&self, operation_id: &str) {
        // Poisoning cannot leave a plain map half-updated; free the destination regardless.
        let mut registry = self
            .registry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        registry.operations.remove(operation_id);
    }
}

/// Frees the destination when the clone's thread ends, whatever way it ends.
struct Running {
    state: Arc<AppState>,
    operation_id: String,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.state.clones.finish(&self.operation_id);
    }
}

/// What "the same destination" means for one-clone-at-a-time: the parent's real
/// path plus the folder name, because the destination itself does not exist yet.
/// `.../dev` and `.../dev/.` are one destination, and a clone into one of them
/// never meets a half-written folder of the other.
fn destination_identity(plan: &ClonePlan) -> PathBuf {
    match fs::canonicalize(&plan.parent) {
        Ok(parent) => parent.join(&plan.folder),
        Err(_) => plan.destination(),
    }
}

/// The environment a destination belongs to, from its path alone: the host, or the
/// distribution a `\\wsl.localhost\<distro>\…` path names.
fn destination_environment(host: Host, path: &str) -> EnvironmentDto {
    match classify_location_on(host, path) {
        LocationKind::WslUnc { distro } => EnvironmentDto::Wsl { distro },
        _ => EnvironmentDto::Native,
    }
}

/// Starts the clone and returns at once. Refused here, before anything runs: a plan
/// Git cannot run, a destination outside the host (a distribution path, a Linux
/// path on Windows), and a destination that already has a clone running. A
/// destination that exists and is not empty is refused by the core, and arrives as
/// the final event.
pub fn clone(
    state: &Arc<AppState>,
    plan: ClonePlanDto,
    sink: impl Fn(CloneEventDto) + Send + 'static,
) -> Result<CloneStartedDto, IpcError> {
    let typed = plan.to_plan()?;
    let input = parse_input_path(&plan.parent).map_err(|_| {
        IpcError::clone_invalid_plan("The destination parent must be an absolute path")
    })?;
    let environment = destination_environment(state.host, input.as_str());
    if environment != EnvironmentDto::Native {
        return Err(IpcError::clone_in_distribution_unavailable());
    }
    // A bare Linux path of a Windows host belongs to no environment: neither
    // Windows Git nor an agent may guess one.
    route_location_on(state.host, input.as_str(), &[]).map_err(IpcError::from)?;

    let cancel = CancelToken::new();
    let operation_id = state
        .clones
        .begin(&destination_identity(&typed), cancel.clone())?;
    let running = Running {
        state: Arc::clone(state),
        operation_id: operation_id.clone(),
    };
    spawn(operation_id, move || {
        let mut relay = CloneEventRelay::new();
        let result = running
            .state
            .clone_runner
            .clone(&typed, &cancel, |event| {
                relay.event(event).into_iter().for_each(&sink)
            })
            .map(|outcome| finished(&running.state, outcome, &environment));
        relay.finish().into_iter().for_each(&sink);
        let result = result.unwrap_or_else(|error| CloneFinalDto::error_of(error.into()));
        drop(running);
        sink(CloneEventDto::Finished {
            result: Box::new(result),
        });
    })
}

/// The result of a clone that ran: a finished clone is opened as a repository here
/// and now; everything else reports what it left at the destination.
fn finished(
    state: &AppState,
    outcome: CloneOutcome,
    environment: &EnvironmentDto,
) -> CloneFinalDto {
    match &outcome.status {
        CloneStatus::Cloned => {
            let destination = outcome.destination.clone();
            // The same registry path as Open, which also records the Recent entry:
            // a clone registers one tab, never a second handle (`D2`).
            match handlers::open_repository(state, destination.to_string_lossy().into_owned()) {
                Ok(opened) => {
                    CloneFinalDto::cloned(opened.repository, PathDto::of_path(&destination))
                }
                Err(error) => CloneFinalDto::error_of(IpcError::new(
                    &error.code,
                    format!(
                        "The clone finished, but the repository could not be opened: {}",
                        error.message
                    ),
                )),
            }
        }
        _ => CloneFinalDto::of_outcome(&outcome, environment.clone()),
    }
}

/// Runs a clone's thread and answers with its operation id.
fn spawn(
    operation_id: String,
    work: impl FnOnce() + Send + 'static,
) -> Result<CloneStartedDto, IpcError> {
    thread::Builder::new()
        .name(format!("evolgit-clone-{operation_id}"))
        .spawn(work)
        .map_err(|error| {
            IpcError::new(
                "internal_error",
                format!("Could not start the clone: {error}"),
            )
        })?;
    Ok(CloneStartedDto { operation_id })
}

/// Asks the running clone to stop; its outcome arrives as its final event.
pub fn cancel_clone(state: &AppState, operation_id: String) -> Result<(), IpcError> {
    let cancel = state
        .clones
        .registry()?
        .operations
        .get(&operation_id)
        .map(|operation| operation.cancel.clone())
        .ok_or_else(IpcError::unknown_clone_operation)?;
    cancel.cancel();
    Ok(())
}

/// Accepts one host key: exactly the key type and fingerprint the screen showed,
/// for the host and port it named, in the environment whose `known_hosts` is
/// written. Nothing is written for a key that is not presented now, for a host
/// whose known key changed, or when the file cannot be written.
pub fn accept_host_key(
    state: &AppState,
    environment: EnvironmentDto,
    host: String,
    port: u16,
    key_type: String,
    fingerprint_sha256: String,
) -> Result<AcceptHostKeyDto, IpcError> {
    if environment != EnvironmentDto::Native {
        return Err(IpcError::clone_in_distribution_unavailable());
    }
    // The host and port become arguments of the environment's own OpenSSH tools and
    // part of a `known_hosts` line, so they are parsed (and refused) exactly as the
    // clone's own source was, never trusted as typed.
    let url = format!("ssh://[{host}]:{port}/");
    let remote = SshRemote::parse(&url).map_err(IpcError::from)?;
    Ok(AcceptHostKeyDto::of(state.host_keys.accept(
        &remote,
        &AcceptedKey::new(key_type, fingerprint_sha256),
    )))
}

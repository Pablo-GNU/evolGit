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
//! `\\wsl.localhost\<distro>\…` destination runs that distribution's agent (`T8`),
//! with the same contract: the agent runs the same core code, its notifications
//! reach the same sink, and its outcome is answered here with the app's own
//! spelling of the destination. A destination in a distribution that is not
//! enabled is refused with a stable code, and Windows Git is never run on a WSL
//! path.
//!
//! Accepting a host key is the only write outside app data, so it carries exactly
//! what the screen showed (the key type and fingerprint the app itself found) and
//! the environment re-fetches the key before appending it (`D11`): a fingerprint
//! that is not presented now, or a host whose known key changed, writes nothing. A
//! distribution's `known_hosts` is written by that distribution's agent, in its own
//! filesystem; the native route writes the host's, and neither writes the other's.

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

use evolgit_agent_client::AgentClient;
use evolgit_core::{
    classify_location_on, parse_input_path, route_location_on, Host, LocationKind, Route,
};
use evolgit_git::{AcceptedKey, CancelToken, CloneOutcome, ClonePlan, CloneStatus, SshRemote};
use evolgit_wire::{
    clone::{
        AcceptHostKeyDto, CloneEventDto, CloneEventRelay, CloneFinalDto, CloneInputsDto,
        ClonePlanDto, CloneRunDto, CloneStartedDto, DestinationAfterDto,
    },
    dto::PathDto,
    environments::EnvironmentDto,
    error::IpcError,
};

use super::handlers::{self, AppState};

/// How a running clone is stopped.
#[derive(Clone)]
enum Cancel {
    /// Git runs here.
    Native(CancelToken),
    /// Git runs in the distribution's agent, which stops it by operation id.
    Agent(Arc<AgentClient>),
}

struct Operation {
    /// The destination it owns while it runs (see [`destination_identity`]).
    destination: PathBuf,
    cancel: Cancel,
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
    fn begin(&self, destination: &Path, cancel: Cancel) -> Result<String, IpcError> {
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
/// never meets a half-written folder of the other. Names are compared the way the
/// destination's own filesystem compares them: a Windows host's own paths ignore
/// case, a distribution's and a Linux host's do not (`T7`, `T8`). A destination
/// inside a distribution cannot be canonicalised from here at all, so it is
/// compared as the distribution's own Linux path ([`distribution_identity`]). A
/// native destination whose parent does not exist yet cannot be canonicalised
/// either, so it is normalised lexically ([`lexical_identity`]).
pub(super) fn destination_identity(host: Host, plan: &ClonePlan) -> PathBuf {
    let parent = plan.parent.to_string_lossy();
    if let LocationKind::WslUnc { distro } = classify_location_on(host, &parent) {
        return distribution_identity(&distro, &parent, &plan.folder);
    }
    let identity = match fs::canonicalize(&plan.parent) {
        Ok(parent) => parent.join(&plan.folder),
        Err(_) => lexical_identity(host, &plan.destination()),
    };
    if names_ignore_case(host, &identity) {
        PathBuf::from(identity.to_string_lossy().to_lowercase())
    } else {
        identity
    }
}

/// The identity of a destination inside a distribution: its name as the distribution
/// list compares names, plus the Linux-side path of the folder, compared exactly
/// because that filesystem is case-sensitive (`T8`). Both UNC host forms
/// (`\\wsl.localhost\`, `\\wsl$\`), the case of the distribution's name, `.` and
/// `..` components, a doubled separator after the host and trailing separators
/// therefore name one destination. The identity is a relative path of plain
/// components, so it can never be mistaken for a native absolute one.
fn distribution_identity(distro: &str, unc_parent: &str, folder: &str) -> PathBuf {
    PathBuf::from("wsl")
        .join(distro.to_ascii_lowercase())
        .join(linux_side_path(unc_parent))
        .join(folder)
}

/// The distribution's own path of a `\\wsl.localhost\<distro>\…` path, normalised
/// lexically: `/` separators, no empty, `.` or `..` component and no trailing
/// separator. Nothing on its filesystem is consulted, because the folder may not
/// exist yet.
fn linux_side_path(unc: &str) -> String {
    let rest = unc
        .strip_prefix(r"\\")
        .or_else(|| unc.strip_prefix("//"))
        .unwrap_or(unc);
    // The server and the distribution's name are not part of its own path, and a
    // doubled separator after them is not an empty component.
    let mut fields = rest
        .split(['\\', '/'])
        .filter(|segment| !segment.is_empty());
    fields.next();
    fields.next();
    let mut segments: Vec<&str> = Vec::new();
    for segment in fields {
        match segment {
            "." => {}
            ".." => {
                segments.pop();
            }
            name => segments.push(name),
        }
    }
    segments.join("/")
}

/// A Windows drive path (`C:\…`, `C:/…`), recognised as such whatever host this
/// runs on, so a destination typed on Windows keeps its own spelling.
fn is_drive_path(text: &str) -> bool {
    matches!(text.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', ..])
}

/// The lexical identity of a native destination whose parent cannot be
/// canonicalised: [`linux_side_path`]'s rules — no empty, `.` or `..` component and no
/// trailing separator — with the path's root kept (a drive, a UNC share, or the
/// leading separator), so `/dev` and `C:/dev` never become one destination. Nothing on
/// the filesystem is consulted, because the destination may not exist yet, so
/// `…/missing` and `…/missing/x/..` are one identity. Each host's own path rules decide
/// what a separator is and what a root is: only a Windows host reads `\` as a
/// separator and a drive or a `\\host\share` as a root, so `C:\dev` and `C:/dev` are
/// one Windows folder and two Linux ones (`T7`, `T8`).
fn lexical_identity(host: Host, path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let separators: &[char] = if host == Host::Windows {
        &['\\', '/']
    } else {
        &['/']
    };
    let fields: Vec<&str> = text
        .split(separators)
        .filter(|field| !field.is_empty())
        .collect();
    let (root, root_fields) = lexical_root(host, &text, &fields);
    let mut segments: Vec<&str> = Vec::new();
    for segment in &fields[root_fields..] {
        match *segment {
            "." => {}
            ".." => {
                segments.pop();
            }
            name => segments.push(name),
        }
    }
    let mut identity = root;
    for segment in segments {
        if !identity.ends_with('/') {
            identity.push('/');
        }
        identity.push_str(segment);
    }
    PathBuf::from(identity)
}

/// The root of a native path and how many of its leading components belong to it: a
/// `..` never removes them, so two drives or two shares never become one destination.
fn lexical_root(host: Host, text: &str, fields: &[&str]) -> (String, usize) {
    if host != Host::Windows {
        // One filesystem, one root: a leading `/`, and nothing a Windows path adds.
        return (
            if text.starts_with('/') {
                "/".to_string()
            } else {
                String::new()
            },
            0,
        );
    }
    match fields.first() {
        Some(drive) if is_drive_path(text) => (drive.to_string(), 1),
        _ if (text.starts_with(r"\\") || text.starts_with("//")) && fields.len() >= 2 => {
            (format!("//{}/{}", fields[0], fields[1]), 2)
        }
        _ if text.starts_with(['\\', '/']) => ("/".to_string(), 0),
        _ => (String::new(), 0),
    }
}

/// Whether the filesystem this destination is on ignores case in names: a Windows
/// host's own paths, but never a path inside a distribution, whose Linux filesystem
/// is case-sensitive.
fn names_ignore_case(host: Host, path: &Path) -> bool {
    host == Host::Windows
        && !matches!(
            classify_location_on(host, &path.to_string_lossy()),
            LocationKind::WslUnc { .. }
        )
}

/// `parent/folder` written the way the destination's own environment writes it: a
/// path typed on Windows keeps its separator even on a build whose `Path::join`
/// would use another one, so the answer names the folder the user chose.
fn destination_spelling(plan: &ClonePlanDto) -> PathBuf {
    let parent = plan.parent.trim_end_matches(['/', '\\']);
    let separator = if plan.parent.contains('\\') {
        '\\'
    } else {
        '/'
    };
    PathBuf::from(format!("{parent}{separator}{}", plan.folder))
}

/// The environment a destination belongs to, from its path alone: the host, or the
/// distribution a `\\wsl.localhost\<distro>\…` path names.
fn destination_environment(host: Host, path: &str) -> EnvironmentDto {
    match classify_location_on(host, path) {
        LocationKind::WslUnc { distro } => EnvironmentDto::Wsl { distro },
        _ => EnvironmentDto::Native,
    }
}

/// Who runs the clone: Git here, or the agent of the distribution the destination
/// is in.
enum Target {
    Native,
    Agent {
        client: Arc<AgentClient>,
        /// The plan as the distribution sees it: its own path, the same folder name.
        plan: ClonePlanDto,
    },
}

/// The distribution `host` and `path` name, if any, with the plan the agent runs.
fn in_distribution(state: &AppState, plan: &ClonePlanDto, path: &str) -> Result<Target, IpcError> {
    let distro = match classify_location_on(state.host, path) {
        LocationKind::WslUnc { distro } => distro,
        _ => return Ok(Target::Native),
    };
    // Cloning in a distribution needs that distribution enabled for EvolGit: Windows
    // Git never runs on its path instead.
    let client = state
        .wsl
        .get(&distro)
        .ok_or_else(IpcError::clone_in_distribution_unavailable)?;
    let linux = match route_location_on(state.host, path, std::slice::from_ref(&distro)) {
        Ok(Route::Wsl { linux_path, .. }) => linux_path,
        _ => return Err(IpcError::clone_in_distribution_unavailable()),
    };
    Ok(Target::Agent {
        client,
        plan: ClonePlanDto {
            parent: linux,
            folder: plan.folder.clone(),
            url: plan.url.clone(),
        },
    })
}

/// Starts the clone and returns at once. Refused here, before anything runs: a plan
/// Git cannot run, a destination in a distribution that is not enabled or on a
/// Linux path of a Windows host, and a destination that already has a clone
/// running. A destination that exists and is not empty is refused by the core or by
/// the agent, and arrives as the final event.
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
    let target = in_distribution(state, &plan, input.as_str())?;
    if matches!(target, Target::Native) {
        // A bare Linux path of a Windows host belongs to no environment: neither
        // Windows Git nor an agent may guess one.
        route_location_on(state.host, input.as_str(), &[]).map_err(IpcError::from)?;
    }
    // The app's own spelling of the destination in the environment the user named:
    // what the UI shows, the tab's identity and the Recent entry (`D2`).
    let destination = destination_spelling(&plan);
    let token = CancelToken::new();
    let cancel = match &target {
        Target::Native => Cancel::Native(token.clone()),
        Target::Agent { client, .. } => Cancel::Agent(Arc::clone(client)),
    };
    let operation_id = state
        .clones
        .begin(&destination_identity(state.host, &typed), cancel)?;
    let running = Running {
        state: Arc::clone(state),
        operation_id: operation_id.clone(),
    };
    match target {
        Target::Native => spawn(operation_id, move || {
            let mut relay = CloneEventRelay::new();
            let result = running
                .state
                .clone_runner
                .clone(&typed, &token, |event| {
                    relay.event(event).into_iter().for_each(&sink)
                })
                .map(|outcome| finished(&running.state, outcome, &environment));
            relay.finish().into_iter().for_each(&sink);
            let result = result.unwrap_or_else(|error| CloneFinalDto::error_of(error.into()));
            drop(running);
            sink(CloneEventDto::Finished {
                result: Box::new(result),
            });
        }),
        Target::Agent {
            client,
            plan: agent_plan,
        } => {
            // The request is on its way to the agent before this returns, so a Cancel
            // that follows is read after it.
            let remote = client.start_clone(&agent_plan, &operation_id)?;
            let waiting = Arc::clone(&client);
            let started = spawn(operation_id.clone(), move || {
                let result = waiting.wait_clone(remote, &sink);
                let result = finished_in_distribution(
                    &running.state,
                    result,
                    &plan,
                    &destination,
                    environment,
                );
                drop(running);
                sink(CloneEventDto::Finished {
                    result: Box::new(result),
                });
            });
            if started.is_err() {
                // Nobody will wait for it: stop what the agent started (best effort).
                let _ = client.cancel_clone(&operation_id);
            }
            started
        }
    }
}

/// The result of a clone that ran here: a finished clone is opened as a repository
/// here and now; everything else reports what it left at the destination.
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

/// The result of a clone the agent ran: the same outcome, with the app's own
/// spelling of the inputs; a finished clone is opened here and now, through the
/// same registry path as Open (which also records the Recent entry, `D2`), so a
/// distribution clone becomes one tab of that distribution (`D5`).
fn finished_in_distribution(
    state: &AppState,
    result: Result<CloneRunDto, IpcError>,
    plan: &ClonePlanDto,
    destination: &Path,
    environment: EnvironmentDto,
) -> CloneFinalDto {
    let run = match result {
        Ok(run) => run,
        Err(error) => return CloneFinalDto::error_of(error),
    };
    // What the agent reports about the inputs, in the app's spelling.
    let inputs = |inputs: &CloneInputsDto| CloneInputsDto {
        plan: plan.clone(),
        destination: PathDto::of_path(destination),
        disk: inputs.disk.clone(),
    };
    let app_inputs = match &run {
        CloneRunDto::Cloned { inputs: agent }
        | CloneRunDto::Cancelled { inputs: agent }
        | CloneRunDto::CancelIncomplete { inputs: agent }
        | CloneRunDto::Failed { inputs: agent, .. } => Some(inputs(agent)),
        _ => None,
    };
    match run {
        CloneRunDto::Cloned { .. } => {
            let path = destination.to_string_lossy().into_owned();
            match handlers::open_repository(state, path) {
                Ok(opened) => {
                    CloneFinalDto::cloned(opened.repository, PathDto::of_path(destination))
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
        other => CloneFinalDto::of_run(
            other,
            environment,
            app_inputs.unwrap_or_else(|| CloneInputsDto {
                plan: plan.clone(),
                destination: PathDto::of_path(destination),
                disk: DestinationAfterDto::Nothing,
            }),
        ),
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

/// Asks the running clone to stop; its outcome arrives as its final event. A clone
/// in a distribution is stopped inside it, by its agent.
pub fn cancel_clone(state: &AppState, operation_id: String) -> Result<(), IpcError> {
    let cancel = state
        .clones
        .registry()?
        .operations
        .get(&operation_id)
        .map(|operation| operation.cancel.clone())
        .ok_or_else(IpcError::unknown_clone_operation)?;
    match cancel {
        Cancel::Native(token) => {
            token.cancel();
            Ok(())
        }
        Cancel::Agent(client) => client.cancel_clone(&operation_id),
    }
}

/// Accepts one host key: exactly the key type and fingerprint the screen showed,
/// for the host and port it named, in the environment whose `known_hosts` is
/// written. Nothing is written for a key that is not presented now, for a host
/// whose known key changed, or when the file cannot be written. A distribution's
/// `known_hosts` is written by its agent, inside that distribution.
pub fn accept_host_key(
    state: &AppState,
    environment: EnvironmentDto,
    host: String,
    port: u16,
    key_type: String,
    fingerprint_sha256: String,
) -> Result<AcceptHostKeyDto, IpcError> {
    let distro = match environment {
        EnvironmentDto::Native => {
            // The host and port become arguments of the environment's own OpenSSH
            // tools and part of a `known_hosts` line, so they are parsed (and
            // refused) exactly as the clone's own source was, never trusted as typed.
            let url = format!("ssh://[{host}]:{port}/");
            let remote = SshRemote::parse(&url).map_err(IpcError::from)?;
            return Ok(AcceptHostKeyDto::of(
                state
                    .host_keys
                    .accept(&remote, &AcceptedKey::new(key_type, fingerprint_sha256)),
            ));
        }
        EnvironmentDto::Wsl { distro } => distro,
    };
    // The same refusal as a destination there: a distribution that is not enabled has
    // no agent to write its trust store.
    let client = state
        .wsl
        .get(&distro)
        .ok_or_else(IpcError::clone_in_distribution_unavailable)?;
    client.accept_host_key(&host, port, &key_type, &fingerprint_sha256)
}

//! The only operations available over IPC. The core owns Git and worktree validation.
//!
//! A repository is served by the native `RepositoryService`, or, when its
//! location is `\\wsl.localhost\<distro>\...` (or `\\wsl$`) of an enabled
//! distribution, by that distribution's agent through `AgentClient`. The
//! routing is here and not in `evolgit-core` because the client answers with
//! wire DTOs and `evolgit-wire` already depends on the core.

use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
    time::Duration,
};

use evolgit_agent_client::{AgentClient, RepositoryHandle};
use evolgit_core::{
    classify_location_on, parse_input_path, route_location_on, warnings as location_warnings, Host,
    LocationCheck, LocationKind, Repository, RepositoryKind, RepositoryService, Route,
};
use evolgit_git::{CloneError, ClonePlanError, CloneRunner, SshHostKeys};
use evolgit_wire::{
    base64::decode,
    dto::PathStateDto,
    input::{check_repository_path, decode_worktree_path},
};

use crate::recent::{self, RecentStore};

use super::{
    clone::CloneState,
    commit::CommitState,
    dto::{
        EnvironmentDto, LocationCheckDto, LocationCheckStateDto, OpenOutcomeDto, OpenRepositoryDto,
        PathDto, RecentRepositoryDto, RepositoryDto, WarningDto, WorktreeDto, WorktreeStatusDto,
    },
    environments::{Environments, DEFAULT_SCAN_BUDGET},
    error::IpcError,
};

type RepositoryId = String;

/// One long-lived agent client per enabled WSL distribution. Empty by default:
/// without an enabled distribution every path is served natively. Distribution
/// names compare case-insensitively, as `route_location` does. Distributions
/// are enabled and disabled while the app runs, hence the lock.
#[derive(Default)]
pub struct WslAgents {
    clients: Mutex<Vec<(String, Arc<AgentClient>)>>,
}

impl WslAgents {
    fn clients(&self) -> MutexGuard<'_, Vec<(String, Arc<AgentClient>)>> {
        // A plain list: a panic elsewhere cannot leave it half-updated.
        self.clients.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Enabling a distribution again replaces its client, whatever the spelling.
    pub fn enable(&self, distro: &str, client: AgentClient) {
        let mut clients = self.clients();
        clients.retain(|(name, _)| !name.eq_ignore_ascii_case(distro));
        clients.push((distro.into(), Arc::new(client)));
    }

    /// Puts `client` in the place of `old`, if `old` is still the client of
    /// `distro`: a distribution disabled (or enabled again) meanwhile keeps
    /// what it has. One critical section, like `disable`.
    pub(super) fn restart(&self, distro: &str, old: &Arc<AgentClient>, client: AgentClient) {
        let mut clients = self.clients();
        if let Some((_, current)) = clients
            .iter_mut()
            .find(|(name, current)| name.eq_ignore_ascii_case(distro) && Arc::ptr_eq(current, old))
        {
            *current = Arc::new(client);
        }
    }

    /// Drops the client of `distro`, which ends its agent process once nothing
    /// else uses it. Returns whether the distribution was enabled.
    pub(super) fn disable(&self, distro: &str) -> bool {
        let mut clients = self.clients();
        let before = clients.len();
        clients.retain(|(name, _)| !name.eq_ignore_ascii_case(distro));
        clients.len() != before
    }

    pub(super) fn get(&self, distro: &str) -> Option<Arc<AgentClient>> {
        self.clients()
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(distro))
            .map(|(_, client)| Arc::clone(client))
    }

    pub(super) fn enabled(&self) -> Vec<String> {
        self.clients()
            .iter()
            .map(|(name, _)| name.clone())
            .collect()
    }
}

/// The program that stands for `wsl.exe`, and what goes before its arguments.
/// Tests point it at a fake.
pub(super) struct WslProgram {
    pub(super) program: PathBuf,
    pub(super) prefix: Vec<OsString>,
}

/// One open repository: what Open answered for its tab, and who serves it. The
/// answer is kept because an Open of the same repository again answers that tab
/// exactly as it was opened, whatever folder named it (`D2`).
#[derive(Clone)]
pub(super) struct Entry {
    pub(super) dto: RepositoryDto,
    pub(super) handle: Handle,
}

/// The handle an open repository is served through.
#[derive(Clone)]
pub(super) enum Handle {
    Native(Repository),
    /// The handle names the agent's id and the agent process that issued it.
    Wsl {
        distro: String,
        client: Arc<AgentClient>,
        remote: RepositoryHandle,
    },
}

/// Whether two environments are the same one. Distribution names compare
/// case-insensitively, as `route_location` and `WslAgents` do.
fn same_environment(one: &EnvironmentDto, other: &EnvironmentDto) -> bool {
    match (one, other) {
        (EnvironmentDto::Native, EnvironmentDto::Native) => true,
        (EnvironmentDto::Wsl { distro: one }, EnvironmentDto::Wsl { distro: other }) => {
            one.eq_ignore_ascii_case(other)
        }
        _ => false,
    }
}

/// Whether `entry` is the tab of the repository that `environment` and the common
/// Git directory name, and the app still has it: one repository is one handle (`D2`),
/// whichever worktree its path names and however often it was opened. The common
/// directories compare as the bytes they carry, which both sides got from the same
/// Git. A handle of a retired agent client names no tab: `revoke` drops it, so it
/// never answers for a repository that is opened again meanwhile.
fn is_open_tab(
    state: &AppState,
    environment: &EnvironmentDto,
    common_dir: &[u8],
    entry: &Entry,
) -> bool {
    same_environment(&entry.dto.environment, environment)
        && decode(&entry.dto.common_dir.raw).is_some_and(|bytes| bytes == common_dir)
        && match &entry.handle {
            Handle::Native(_) => true,
            Handle::Wsl { distro, client, .. } => state
                .wsl
                .get(distro)
                .is_some_and(|current| Arc::ptr_eq(&current, client)),
        }
}

pub struct AppState {
    pub(super) service: RepositoryService,
    /// Reviewed snapshots and running commits.
    pub(super) commits: CommitState,
    /// The clones that are running, one per destination.
    pub(super) clones: CloneState,
    /// The Git a clone runs and the OpenSSH tools a host-key check and acceptance use.
    pub(super) clone_runner: CloneRunner,
    pub(super) host_keys: SshHostKeys,
    pub(super) wsl: WslAgents,
    pub(super) host: Host,
    pub(super) wsl_program: WslProgram,
    /// The agent shipped with the app, installed into a distribution on enabling.
    pub(super) agent_bundle: Option<PathBuf>,
    /// The Recent list in the app data directory; without a directory it
    /// remembers nothing (a state built outside the app writes no file).
    pub(super) recent: RecentStore,
    /// Detection cache, pending confirmations, enabling in progress. The set of
    /// enabled environments lives for the app session only: there is no settings
    /// store in this repository yet.
    pub(super) environments: Environments,
    /// The time a whole rescan may take, probes included.
    pub(super) scan_budget: Duration,
    /// Tests: how long a rescan waits right after it began, before its first
    /// command (time that passes while the scan is not yet running).
    #[cfg(test)]
    pub(super) scan_entry_delay: Duration,
    repos: Mutex<HashMap<RepositoryId, Entry>>,
    next_id: AtomicU64,
}

impl Default for AppState {
    fn default() -> Self {
        Self::with_service(RepositoryService::new())
    }
}

impl AppState {
    pub fn with_service(service: RepositoryService) -> Self {
        Self {
            service,
            commits: CommitState::default(),
            clones: CloneState::default(),
            clone_runner: CloneRunner::new(),
            host_keys: SshHostKeys::new(),
            wsl: WslAgents::default(),
            host: Host::current(),
            wsl_program: WslProgram {
                program: "wsl.exe".into(),
                prefix: Vec::new(),
            },
            agent_bundle: None,
            recent: RecentStore::default(),
            environments: Environments::default(),
            scan_budget: DEFAULT_SCAN_BUDGET,
            #[cfg(test)]
            scan_entry_delay: Duration::ZERO,
            repos: Mutex::default(),
            next_id: AtomicU64::new(1),
        }
    }

    /// The host whose path rules apply; tests inject the one they are not on.
    pub fn with_host(mut self, host: Host) -> Self {
        self.host = host;
        self
    }

    pub fn with_wsl_agents(mut self, wsl: WslAgents) -> Self {
        self.wsl = wsl;
        self
    }

    /// Runs `program prefix... --list --verbose` and the installer commands
    /// instead of `wsl.exe`; a fake in tests.
    pub fn with_wsl_program<I, A>(mut self, program: impl Into<PathBuf>, prefix: I) -> Self
    where
        I: IntoIterator<Item = A>,
        A: Into<OsString>,
    {
        self.wsl_program = WslProgram {
            program: program.into(),
            prefix: prefix.into_iter().map(Into::into).collect(),
        };
        self
    }

    /// How long one `rescan_environments` may take in all (60 s by default).
    pub fn with_scan_budget(mut self, budget: Duration) -> Self {
        self.scan_budget = budget;
        self
    }

    #[cfg(test)]
    pub(super) fn with_scan_entry_delay(mut self, delay: Duration) -> Self {
        self.scan_entry_delay = delay;
        self
    }

    /// The agent binary that enabling a distribution installs.
    pub fn with_agent_bundle(mut self, path: impl Into<PathBuf>) -> Self {
        self.agent_bundle = Some(path.into());
        self
    }

    /// Tests: the Git a clone runs. A stand-in program keeps a case from depending
    /// on this machine's Git, and lets a test hold a clone open.
    #[cfg(test)]
    pub(super) fn with_clone_runner(mut self, runner: CloneRunner) -> Self {
        self.clone_runner = runner;
        self
    }

    /// Tests: the OpenSSH tools and the HOME whose `known_hosts` an acceptance
    /// writes, so that no test ever reads the real one.
    #[cfg(test)]
    pub(super) fn with_host_keys(mut self, host_keys: SshHostKeys) -> Self {
        self.host_keys = host_keys;
        self
    }

    /// Reads and writes the Recent list in `store`: the app data directory in the
    /// app, a temporary directory in tests.
    pub fn with_recent(mut self, store: RecentStore) -> Self {
        self.recent = store;
        self
    }

    /// Records `repository` in the Recent list, most recent first. Best effort:
    /// a list that cannot be written never fails the Open (or the Clone) that
    /// recorded it, and nothing about the failure is logged: the paths are the
    /// user's.
    pub(super) fn remember_recent(&self, repository: &RepositoryDto) {
        let _ = self
            .recent
            .record(RecentRepositoryDto::opened(repository, recent::now_ms()));
    }

    /// Forgets the open repositories served by `distro`'s agent, except through
    /// the client that is enabled now: their ids answer `unknown_repository` from
    /// now on. Called when the distribution is disabled or enabled again (a new
    /// client): a handle never outlives the client that issued it.
    pub(super) fn revoke(&self, distro: &str) -> Result<(), IpcError> {
        let current = self.wsl.get(distro);
        self.repos()?.retain(|_, entry| match &entry.handle {
            Handle::Wsl {
                distro: served,
                client,
                ..
            } if served.eq_ignore_ascii_case(distro) => current
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, client)),
            _ => true,
        });
        Ok(())
    }

    /// Tests: makes the native repository `id` look like one reached through the
    /// WSL share of `distro`, which no native open can produce on Linux.
    #[cfg(test)]
    pub(super) fn insert_unc_for_test(&self, id: &str, distro: &str) {
        if let Some(entry) = self.repos().ok().as_mut().and_then(|r| r.get_mut(id)) {
            if let Handle::Native(repository) = &mut entry.handle {
                repository.location = LocationKind::WslUnc {
                    distro: distro.into(),
                };
                entry.dto.location = super::dto::LocationDto::WslUnc {
                    distro: distro.into(),
                };
            }
        }
    }

    fn repos(&self) -> Result<MutexGuard<'_, HashMap<RepositoryId, Entry>>, IpcError> {
        self.repos
            .lock()
            .map_err(|_| IpcError::new("internal_error", "Repository state is unavailable"))
    }

    /// The open repository that `environment` and the common Git directory name:
    /// one repository is one handle, whichever worktree the path names (`D2`), so
    /// at most one entry answers. The answer is the tab as it was opened.
    fn open_tab(
        &self,
        environment: &EnvironmentDto,
        common_dir: &[u8],
    ) -> Result<Option<RepositoryDto>, IpcError> {
        Ok(self
            .repos()?
            .values()
            .find(|entry| is_open_tab(self, environment, common_dir, entry))
            .map(|entry| entry.dto.clone()))
    }

    // Do not hold the map lock while performing blocking Git operations.
    pub(super) fn repository(&self, id: &str) -> Result<Entry, IpcError> {
        self.repos()?
            .get(id)
            .cloned()
            .ok_or_else(IpcError::unknown_repository)
    }
}

pub fn open_repository(state: &AppState, path: String) -> Result<OpenRepositoryDto, IpcError> {
    check_repository_path(&path)?;
    // A path that does not parse goes to the native service for its error.
    let route = match parse_input_path(&path) {
        Ok(input) => route_location_on(state.host, input.as_str(), &state.wsl.enabled())?,
        Err(_) => Route::Native { path: path.clone() },
    };
    let (handle, mut dto) = match route {
        Route::Native { path } => {
            // A path of a WSL distribution that is not enabled has no agent, and no host
            // Git reads the distribution's files over its UNC path instead: the refusal
            // comes before any native read, on both hosts (S2, slice 2 D8).
            if matches!(
                classify_location_on(state.host, &path),
                LocationKind::WslUnc { .. }
            ) {
                return Err(IpcError::wsl_commit_unavailable());
            }
            let repository = state.service.open_repository(&path)?;
            let dto = RepositoryDto::from_repository(String::new(), repository.clone());
            (Handle::Native(repository), dto)
        }
        Route::Wsl { distro, linux_path } => {
            let client = state
                .wsl
                .get(&distro)
                .ok_or_else(|| IpcError::agent_failed("The WSL distribution is not enabled"))?;
            let opened = client.open_repository(&linux_path)?;
            let handle = Handle::Wsl {
                distro: distro.clone(),
                client: Arc::clone(&client),
                remote: opened.handle,
            };
            let mut dto = opened.repository;
            dto.environment = EnvironmentDto::Wsl { distro };
            (handle, dto)
        }
    };
    // The identity of the repository this open found, before it is named: the
    // environment and the common Git directory (`D2`).
    let common_dir = decode(&dto.common_dir.raw).unwrap_or_default();
    let mut repos = state.repos()?;
    // Disabling removes the client and then revokes under this same lock: a
    // repository opened meanwhile must not survive it.
    if let Handle::Wsl {
        distro,
        client,
        remote,
    } = &handle
    {
        let enabled = state.wsl.get(distro);
        if !enabled.is_some_and(|current| Arc::ptr_eq(&current, client)) {
            drop(repos);
            // The agent still holds the repository the app will never use. Best
            // effort, as in `close_repository`.
            let _ = client.close_repository(remote);
            return Err(IpcError::agent_failed(
                "The WSL distribution was disabled or enabled again while the repository was opening; open it again",
            ));
        }
    }
    // One repository is one handle (`D2`): an open that finds it already registered
    // answers that tab and registers nothing. The lookup and the insert are one
    // critical section, so two Opens of one repository at once cannot both register it.
    if let Some(tab) = repos
        .values()
        .find(|entry| is_open_tab(state, &dto.environment, &common_dir, entry))
    {
        let tab = tab.dto.clone();
        drop(repos);
        release_unused(&handle)?;
        // An open that answered a tab still counts as opening that repository: the
        // Recent list says when each repository was last opened, so this Open moves
        // its entry to the top too, as every Open did before duplicates were detected.
        state.remember_recent(&tab);
        return Ok(OpenRepositoryDto {
            outcome: OpenOutcomeDto::AlreadyOpen,
            repository: tab,
        });
    }
    let number = state
        .next_id
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |number| {
            number.checked_add(1)
        })
        .map_err(|_| IpcError::new("internal_error", "Repository IDs are exhausted"))?;
    let id = format!("r{number}");
    dto.id = id;
    repos.insert(
        dto.id.clone(),
        Entry {
            dto: dto.clone(),
            handle,
        },
    );
    drop(repos);
    state.remember_recent(&dto);
    Ok(dto.into())
}

/// Closes the handle of a repository the app does not keep, so that an Open that
/// answered a tab leaves nothing behind in the distribution. A handle that cannot be
/// closed is reported: the app would otherwise hold nothing it could close.
fn release_unused(handle: &Handle) -> Result<(), IpcError> {
    if let Handle::Wsl { client, remote, .. } = handle {
        close_agent_handle(client, remote)?;
    }
    Ok(())
}

/// Closes one agent handle, saying so when the agent refuses: the repository would
/// stay open there with nothing in the app naming it.
fn close_agent_handle(client: &AgentClient, remote: &RepositoryHandle) -> Result<(), IpcError> {
    client.close_repository(remote).map_err(|error| {
        IpcError::agent_failed(format!(
            "The repository could not be closed in the distribution: {}",
            error.message
        ))
    })
}

/// The read-only check Open runs first (`D4`): what the app would do with this
/// path, without opening anything, creating anything or registering a handle.
/// A path that is a subfolder or a linked worktree folder answers with the
/// repository root Open would register, and an open repository answers with the
/// id of its tab (`D2`).
///
/// `url` is the Clone dialog's source URL (`T14`). With it, a destination that
/// already holds the clone of that URL answers `alreadyCloned`, and the app opens
/// the clone that is there instead of cloning over it. For a plain native
/// destination, the clone guard checks whether the path is available. Open
/// carries no URL and neither reads remotes nor checks destination occupancy.
pub fn check_location(
    state: &AppState,
    path: String,
    url: Option<String>,
) -> Result<LocationCheckDto, IpcError> {
    check_repository_path(&path)?;
    // A path that does not parse goes to the native service for its error.
    let route = match parse_input_path(&path) {
        Ok(input) => route_location_on(state.host, input.as_str(), &state.wsl.enabled())?,
        Err(_) => Route::Native { path: path.clone() },
    };
    match route {
        Route::Native { path } => {
            // A path of a WSL distribution that is not enabled belongs to no host
            // Git: it is a state, never a native read of the UNC path (S2).
            if let LocationKind::WslUnc { distro } = classify_location_on(state.host, &path) {
                return Ok(LocationCheckDto::without_repository(
                    LocationCheckStateDto::DistributionNotEnabled,
                    EnvironmentDto::Wsl { distro },
                    Vec::new(),
                ));
            }
            checked_by_the_host(state, &path, url.as_deref())
        }
        // The URL is answered on the native route only: the agent's read-only probes
        // (`open_repository`, `path_state`, protocol 4) report no remote, so a
        // destination in a distribution keeps the board's "not empty" refusal instead
        // of "Already cloned here" (T14, a documented gap; the protocol is unchanged).
        Route::Wsl { distro, linux_path } => checked_by_the_agent(state, &distro, &linux_path),
    }
}

/// A Clone destination that already holds the clone of the URL the check carried
/// (`T14`): the board offers that clone, with the button reading Open, instead of
/// refusing a folder it would never overwrite. Only a repository's own root answers
/// it — a folder inside one is no clone destination — and only the native route can
/// read the `origin` remote. A linked worktree root and a bare repository share their
/// repository's `origin`, so neither is a clone destination: both keep the answer
/// Open gives them (`F1`).
fn already_cloned(
    state: &AppState,
    repository: &Repository,
    url: Option<&str>,
    warnings: Vec<WarningDto>,
) -> Result<Option<LocationCheckDto>, IpcError> {
    let Some(url) = url else { return Ok(None) };
    if repository.is_linked_worktree || repository.kind == RepositoryKind::Bare {
        return Ok(None);
    }
    if !state.service.is_clone_of(repository, url)? {
        return Ok(None);
    }
    Ok(Some(LocationCheckDto::already_cloned(
        EnvironmentDto::Native,
        repository.root.clone().into(),
        warnings,
    )))
}

/// What a check found in a repository, before the answer names its state.
struct Checked {
    environment: EnvironmentDto,
    root: PathDto,
    common_dir: Vec<u8>,
    /// The typed path is a linked worktree's own folder.
    worktree: bool,
    /// The typed path is the repository's own folder, not one below it.
    exact: bool,
    warnings: Vec<WarningDto>,
}

impl Checked {
    fn of_repository(
        environment: EnvironmentDto,
        repository: &Repository,
        exact: bool,
        warnings: Vec<WarningDto>,
    ) -> Self {
        Self {
            environment,
            root: repository.root.clone().into(),
            common_dir: repository.common_dir.as_bytes().to_vec(),
            worktree: repository.is_linked_worktree,
            exact,
            warnings,
        }
    }

    /// `alreadyOpen` wins over the worktree and subfolder states: it is the one
    /// that sends Open to the tab instead of registering a second handle (`D2`).
    fn answer(self, state: &AppState) -> Result<LocationCheckDto, IpcError> {
        if let Some(tab) = state.open_tab(&self.environment, &self.common_dir)? {
            return Ok(LocationCheckDto::already_open(
                self.environment,
                tab.id,
                self.root,
                self.warnings,
            ));
        }
        let found = match (self.exact, self.worktree) {
            (true, true) => LocationCheckStateDto::Worktree,
            (true, false) => LocationCheckStateDto::Ready,
            (false, _) => LocationCheckStateDto::Subfolder,
        };
        Ok(LocationCheckDto::found(
            found,
            self.environment,
            self.root,
            self.warnings,
        ))
    }
}

fn checked_by_the_host(
    state: &AppState,
    path: &str,
    url: Option<&str>,
) -> Result<LocationCheckDto, IpcError> {
    let environment = EnvironmentDto::Native;
    // The notes of a location do not depend on there being a repository in it: a
    // `/mnt/c` path is slow whether or not it holds one.
    let warnings = || {
        location_warnings(classify_location_on(state.host, path))
            .into_iter()
            .map(WarningDto::from)
            .collect()
    };
    Ok(match state.service.check_location(path)? {
        LocationCheck::Repository(repository) => {
            if let Some(found) = already_cloned(state, &repository, url, warnings())? {
                return Ok(found);
            }
            let mut answer =
                Checked::of_repository(environment, &repository, true, warnings()).answer(state)?;
            if url.is_none() && answer.state == LocationCheckStateDto::Worktree {
                answer.worktree_repository_root = state
                    .service
                    .primary_worktree_path(&repository)?
                    .map(PathDto::from);
            }
            answer
        }
        LocationCheck::Subfolder(repository) => {
            Checked::of_repository(environment, &repository, false, warnings()).answer(state)?
        }
        LocationCheck::Missing => LocationCheckDto::without_repository(
            LocationCheckStateDto::MissingFolder,
            environment,
            warnings(),
        ),
        LocationCheck::NotARepository => {
            let mut answer = LocationCheckDto::without_repository(
                LocationCheckStateDto::NotARepository,
                environment,
                warnings(),
            );
            if url.is_some() {
                match CloneRunner::check_destination(Path::new(path)) {
                    Ok(()) => {}
                    Err(CloneError::Plan(ClonePlanError::DestinationExists { .. })) => {
                        answer.destination_not_empty = Some(true);
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            answer
        }
    })
}

fn checked_by_the_agent(
    state: &AppState,
    distro: &str,
    linux_path: &str,
) -> Result<LocationCheckDto, IpcError> {
    let environment = EnvironmentDto::Wsl {
        distro: distro.into(),
    };
    let client = state
        .wsl
        .get(distro)
        .ok_or_else(|| IpcError::agent_failed("The WSL distribution is not enabled"))?;
    // The notes of the distribution's own path, classified by its own filesystem and
    // not by the host's: a distribution is Linux, so `/mnt/<drive>` is the Windows mount
    // it sees, in every state and not only when it finds a repository there (R3-001).
    let warnings = || {
        location_warnings(classify_location_on(Host::Linux, linux_path))
            .into_iter()
            .map(WarningDto::from)
            .collect()
    };
    let opened = match client.open_repository(linux_path) {
        Ok(opened) => opened,
        // The agent's answer for a folder that is not there, for one that is not a
        // repository at all, and for a path that is not a folder; it classified the
        // last two before any handle. A path that is not a folder is not a missing
        // folder (R3-002): the agent's read probe tells a file from one that is not
        // there, as the native check already does.
        Err(error) if error.code == "invalid_path" => {
            let state = match client.path_state(linux_path) {
                Ok(PathStateDto::File) => LocationCheckStateDto::NotARepository,
                Ok(_) => LocationCheckStateDto::MissingFolder,
                Err(error) if error.code == "invalid_path" => LocationCheckStateDto::MissingFolder,
                // The probe itself could not run: say so instead of calling the path gone.
                Err(error) => return Err(error),
            };
            return Ok(LocationCheckDto::without_repository(
                state,
                environment,
                warnings(),
            ));
        }
        Err(error) if error.code == "not_a_repository" => {
            return Ok(LocationCheckDto::without_repository(
                LocationCheckStateDto::NotARepository,
                environment,
                warnings(),
            ))
        }
        Err(error) => return Err(error),
    };
    // A check registers nothing, so the agent's handle of it goes away at once. If the
    // agent refuses, the check reports it instead of a success that would hide a handle
    // no tab of the app can ever close (R4-001).
    close_agent_handle(&client, &opened.handle)?;
    let repository = opened.repository;
    let exact = is_the_same_folder(linux_path, &repository.root.display);
    Checked {
        environment,
        root: repository.root,
        // A common directory that does not decode names no open repository.
        common_dir: decode(&repository.common_dir.raw).unwrap_or_default(),
        worktree: repository.is_linked_worktree,
        exact,
        warnings: repository.warnings,
    }
    .answer(state)
}

/// Whether a typed path is the folder the agent reports as its root. Only the
/// spelling is compared, because the distribution's filesystem is not reachable
/// from the host: a `..` component that survived would answer `subfolder`, which
/// resolves to the same root and registers the same repository.
fn is_the_same_folder(path: &str, root: &str) -> bool {
    path.trim_end_matches('/') == root.trim_end_matches('/')
}

/// The Recent list: at most ten entries, most recent first. A missing,
/// unreadable or corrupt file is an empty list, never an error.
pub fn recent_repositories(state: &AppState) -> Vec<RecentRepositoryDto> {
    state.recent.list()
}

pub fn list_worktrees(
    state: &AppState,
    repository_id: String,
) -> Result<Vec<WorktreeDto>, IpcError> {
    match state.repository(&repository_id)?.handle {
        Handle::Native(repository) => {
            let entries = state.service.list_worktrees(&repository)?;
            Ok(entries.into_iter().map(WorktreeDto::from).collect())
        }
        Handle::Wsl { client, remote, .. } => client.list_worktrees(&remote),
    }
}

pub fn worktree_status(
    state: &AppState,
    repository_id: String,
    worktree_path_raw: String,
) -> Result<WorktreeStatusDto, IpcError> {
    let path = decode_worktree_path(&worktree_path_raw)?;
    match state.repository(&repository_id)?.handle {
        Handle::Native(repository) => Ok(state.service.worktree_status(&repository, &path)?.into()),
        Handle::Wsl { client, remote, .. } => client.worktree_status(&remote, &worktree_path_raw),
    }
}

pub fn close_repository(state: &AppState, repository_id: String) -> Result<(), IpcError> {
    let entry = state
        .repos()?
        .remove(&repository_id)
        .ok_or_else(IpcError::unknown_repository)?;
    state.commits.forget_repository(&repository_id)?;
    if let Handle::Wsl { client, remote, .. } = entry.handle {
        // Best effort: if the agent is gone, so is its handle on the repository,
        // and a handle of an earlier agent process never reaches the new one.
        let _ = client.close_repository(&remote);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn poisoned_registry_returns_internal_error() {
        let state = AppState::default();
        std::thread::scope(|scope| {
            assert!(scope
                .spawn(|| {
                    let _guard = state.repos.lock().unwrap();
                    panic!("poison test repository registry");
                })
                .join()
                .is_err());
        });
        assert_eq!(
            list_worktrees(&state, "r1".into()).unwrap_err().code,
            "internal_error"
        );
        assert_eq!(
            worktree_status(&state, "r1".into(), "L2E=".into())
                .unwrap_err()
                .code,
            "internal_error"
        );
        assert_eq!(
            close_repository(&state, "r1".into()).unwrap_err().code,
            "internal_error"
        );
    }
}

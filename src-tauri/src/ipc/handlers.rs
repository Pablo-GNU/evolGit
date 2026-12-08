//! The only operations available over IPC. The core owns Git and worktree validation.
//!
//! A repository is served by the native `RepositoryService`, or, when its
//! location is `\\wsl.localhost\<distro>\...` (or `\\wsl$`) of an enabled
//! distribution, by that distribution's agent through `AgentClient`. The
//! routing is here and not in `evolgit-core` because the client answers with
//! wire DTOs and `evolgit-wire` already depends on the core.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
};

use evolgit_agent_client::{AgentClient, RepositoryHandle};
use evolgit_core::{
    parse_input_path, route_location_on, Host, Repository, RepositoryService, Route,
};
use evolgit_wire::input::{check_repository_path, decode_worktree_path};

use super::{
    dto::{RepositoryDto, WorktreeDto, WorktreeStatusDto},
    error::IpcError,
};

type RepositoryId = String;

/// One long-lived agent client per enabled WSL distribution. Empty by default:
/// without an enabled distribution every path is served natively. Distribution
/// names compare case-insensitively, as `route_location` does.
#[derive(Default)]
pub struct WslAgents {
    clients: Vec<(String, Arc<AgentClient>)>,
}

impl WslAgents {
    /// Enabling a distribution again replaces its client, whatever the spelling.
    pub fn enable(mut self, distro: &str, client: AgentClient) -> Self {
        self.clients
            .retain(|(name, _)| !name.eq_ignore_ascii_case(distro));
        self.clients.push((distro.into(), Arc::new(client)));
        self
    }

    pub(super) fn get(&self, distro: &str) -> Option<Arc<AgentClient>> {
        self.clients
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(distro))
            .map(|(_, client)| Arc::clone(client))
    }

    pub(super) fn enabled(&self) -> Vec<String> {
        self.clients.iter().map(|(name, _)| name.clone()).collect()
    }
}

/// Who serves an open repository.
#[derive(Clone)]
enum Entry {
    Native(Repository),
    /// The handle names the agent's id and the agent process that issued it.
    Wsl {
        client: Arc<AgentClient>,
        remote: RepositoryHandle,
    },
}

pub struct AppState {
    service: RepositoryService,
    wsl: WslAgents,
    host: Host,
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
            wsl: WslAgents::default(),
            host: Host::current(),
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

    fn repos(&self) -> Result<MutexGuard<'_, HashMap<RepositoryId, Entry>>, IpcError> {
        self.repos
            .lock()
            .map_err(|_| IpcError::new("internal_error", "Repository state is unavailable"))
    }

    // Do not hold the map lock while performing blocking Git operations.
    fn repository(&self, id: &str) -> Result<Entry, IpcError> {
        self.repos()?
            .get(id)
            .cloned()
            .ok_or_else(IpcError::unknown_repository)
    }
}

pub fn open_repository(state: &AppState, path: String) -> Result<RepositoryDto, IpcError> {
    check_repository_path(&path)?;
    // A path that does not parse goes to the native service for its error.
    let route = match parse_input_path(&path) {
        Ok(input) => route_location_on(state.host, input.as_str(), &state.wsl.enabled())?,
        Err(_) => Route::Native { path: path.clone() },
    };
    let (entry, mut dto) = match route {
        Route::Native { .. } => {
            let repository = state.service.open_repository(&path)?;
            let dto = RepositoryDto::from_repository(String::new(), repository.clone());
            (Entry::Native(repository), dto)
        }
        Route::Wsl { distro, linux_path } => {
            let client = state
                .wsl
                .get(&distro)
                .ok_or_else(|| IpcError::agent_failed("The WSL distribution is not enabled"))?;
            let opened = client.open_repository(&linux_path)?;
            let entry = Entry::Wsl {
                client,
                remote: opened.handle,
            };
            (entry, opened.repository)
        }
    };
    let mut repos = state.repos()?;
    let number = state
        .next_id
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |number| {
            number.checked_add(1)
        })
        .map_err(|_| IpcError::new("internal_error", "Repository IDs are exhausted"))?;
    let id = format!("r{number}");
    repos.insert(id.clone(), entry);
    dto.id = id;
    Ok(dto)
}

pub fn list_worktrees(
    state: &AppState,
    repository_id: String,
) -> Result<Vec<WorktreeDto>, IpcError> {
    match state.repository(&repository_id)? {
        Entry::Native(repository) => {
            let entries = state.service.list_worktrees(&repository)?;
            Ok(entries.into_iter().map(WorktreeDto::from).collect())
        }
        Entry::Wsl { client, remote } => client.list_worktrees(&remote),
    }
}

pub fn worktree_status(
    state: &AppState,
    repository_id: String,
    worktree_path_raw: String,
) -> Result<WorktreeStatusDto, IpcError> {
    let path = decode_worktree_path(&worktree_path_raw)?;
    match state.repository(&repository_id)? {
        Entry::Native(repository) => Ok(state.service.worktree_status(&repository, &path)?.into()),
        Entry::Wsl { client, remote } => client.worktree_status(&remote, &worktree_path_raw),
    }
}

pub fn close_repository(state: &AppState, repository_id: String) -> Result<(), IpcError> {
    let entry = state
        .repos()?
        .remove(&repository_id)
        .ok_or_else(IpcError::unknown_repository)?;
    if let Entry::Wsl { client, remote } = entry {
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

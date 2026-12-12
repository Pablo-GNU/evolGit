//! The only operations available over IPC. The core owns Git and worktree validation.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, MutexGuard,
    },
};

use evolgit_core::{Repository, RepositoryService};
use evolgit_git::path::GitPath;

use super::{
    base64,
    dto::{RepositoryDto, WorktreeDto, WorktreeStatusDto},
    error::IpcError,
};

const MAX_PATH_BYTES: usize = 4096;
const MAX_RAW_BYTES: usize = 16 * 1024;
type RepositoryId = String;

pub struct AppState {
    service: RepositoryService,
    repos: Mutex<HashMap<RepositoryId, Repository>>,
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
            repos: Mutex::default(),
            next_id: AtomicU64::new(1),
        }
    }

    fn repos(&self) -> Result<MutexGuard<'_, HashMap<RepositoryId, Repository>>, IpcError> {
        self.repos
            .lock()
            .map_err(|_| IpcError::new("internal_error", "Repository state is unavailable"))
    }

    // Do not hold the map lock while performing blocking Git operations.
    fn repository(&self, id: &str) -> Result<Repository, IpcError> {
        self.repos()?
            .get(id)
            .cloned()
            .ok_or_else(unknown_repository)
    }
}

fn unknown_repository() -> IpcError {
    IpcError::new("unknown_repository", "Repository is not open")
}

pub fn open_repository(state: &AppState, path: String) -> Result<RepositoryDto, IpcError> {
    if path.len() > MAX_PATH_BYTES {
        return Err(IpcError::new(
            "invalid_path",
            "Repository path exceeds 4096 bytes",
        ));
    }
    let repository = state.service.open_repository(&path)?;
    let mut repos = state.repos()?;
    let number = state
        .next_id
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |number| {
            number.checked_add(1)
        })
        .map_err(|_| IpcError::new("internal_error", "Repository IDs are exhausted"))?;
    let id = format!("r{number}");
    repos.insert(id.clone(), repository.clone());
    Ok(RepositoryDto::from_repository(id, repository))
}

pub fn list_worktrees(
    state: &AppState,
    repository_id: String,
) -> Result<Vec<WorktreeDto>, IpcError> {
    let repository = state.repository(&repository_id)?;
    let entries = state.service.list_worktrees(&repository)?;
    Ok(entries.into_iter().map(WorktreeDto::from).collect())
}

pub fn worktree_status(
    state: &AppState,
    repository_id: String,
    worktree_path_raw: String,
) -> Result<WorktreeStatusDto, IpcError> {
    if worktree_path_raw.len() > MAX_RAW_BYTES {
        return Err(IpcError::new(
            "invalid_path",
            "Encoded worktree path exceeds 16 KiB",
        ));
    }
    let bytes = base64::decode(&worktree_path_raw)
        .filter(|bytes| !bytes.is_empty() && !bytes.contains(&0))
        .ok_or_else(|| {
            IpcError::new(
                "invalid_path",
                "Expected a non-empty base64 path without NUL bytes",
            )
        })?;
    let repository = state.repository(&repository_id)?;
    let status = state
        .service
        .worktree_status(&repository, &GitPath::from(bytes))?;
    Ok(status.into())
}

pub fn close_repository(state: &AppState, repository_id: String) -> Result<(), IpcError> {
    state
        .repos()?
        .remove(&repository_id)
        .map(|_| ())
        .ok_or_else(unknown_repository)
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

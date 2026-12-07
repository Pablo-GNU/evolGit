use std::sync::Arc;

use tauri::State;

use crate::ipc::{
    dto::{RepositoryDto, WorktreeDto, WorktreeStatusDto},
    error::IpcError,
    handlers::{self, AppState},
};

async fn blocking<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, IpcError> + Send + 'static,
) -> Result<T, IpcError> {
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|_| IpcError::new("internal_error", "Repository worker failed"))?
}

#[tauri::command]
pub(crate) async fn open_repository(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<RepositoryDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || handlers::open_repository(&state, path)).await
}

#[tauri::command]
pub(crate) async fn list_worktrees(
    state: State<'_, Arc<AppState>>,
    repository_id: String,
) -> Result<Vec<WorktreeDto>, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || handlers::list_worktrees(&state, repository_id)).await
}

#[tauri::command]
pub(crate) async fn worktree_status(
    state: State<'_, Arc<AppState>>,
    repository_id: String,
    worktree_path_raw: String,
) -> Result<WorktreeStatusDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || handlers::worktree_status(&state, repository_id, worktree_path_raw)).await
}

#[tauri::command]
pub(crate) async fn close_repository(
    state: State<'_, Arc<AppState>>,
    repository_id: String,
) -> Result<(), IpcError> {
    handlers::close_repository(state.inner(), repository_id)
}

use std::sync::Arc;

use tauri::State;

use crate::ipc::{
    dto::{
        EnableEnvironmentDto, EnvironmentEntryDto, InstallAgentDto, RepositoryDto, WorktreeDto,
        WorktreeStatusDto,
    },
    environments,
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

#[tauri::command]
pub(crate) async fn list_environments(
    state: State<'_, Arc<AppState>>,
    include_tool_owned: bool,
) -> Result<Vec<EnvironmentEntryDto>, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || environments::list_environments(&state, include_tool_owned)).await
}

#[tauri::command]
pub(crate) async fn rescan_environments(
    state: State<'_, Arc<AppState>>,
    include_tool_owned: bool,
) -> Result<Vec<EnvironmentEntryDto>, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || environments::rescan_environments(&state, include_tool_owned)).await
}

/// Installing waits for `wsl.exe`, so it runs off the UI thread like every
/// command here; its commands have deadlines.
#[tauri::command]
pub(crate) async fn enable_environment(
    state: State<'_, Arc<AppState>>,
    name: String,
    confirmation: Option<String>,
) -> Result<EnableEnvironmentDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || environments::enable_environment(&state, name, confirmation)).await
}

/// Installs the agent without enabling the distribution; waits for `wsl.exe`
/// like `enable_environment`.
#[tauri::command]
pub(crate) async fn install_agent(
    state: State<'_, Arc<AppState>>,
    name: String,
    confirmation: Option<String>,
) -> Result<InstallAgentDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || environments::install_agent(&state, name, confirmation)).await
}

#[tauri::command]
pub(crate) async fn disable_environment(
    state: State<'_, Arc<AppState>>,
    name: String,
) -> Result<(), IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || environments::disable_environment(&state, name)).await
}

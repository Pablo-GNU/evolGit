use std::sync::Arc;

use evolgit_wire::{
    diff::WorktreeDiffDto,
    discard::{DiscardPreviewDto, DiscardResultDto},
    stage::{StageEventDto, StageLockDto},
};
use tauri::{ipc::Channel, State};

use crate::ipc::{
    clone as clone_ops, commit as commit_ops,
    dto::{
        AcceptHostKeyDto, CloneEventDto, ClonePlanDto, CloneStartedDto, CommitContextDto,
        CommitEventDto, CommitPlanDto, CommitPreviewDto, CommitStartedDto, EnableEnvironmentDto,
        EnvironmentDto, EnvironmentEntryDto, InstallAgentDto, LocationCheckDto, OpenRepositoryDto,
        RecentRepositoryDto, WorktreeDto, WorktreeStatusDto,
    },
    environments,
    error::IpcError,
    handlers::{self, AppState},
    worktree::{
        self, WorktreeDiffRequest, WorktreeDiscardPreviewRequest, WorktreeDiscardRequest,
        WorktreeStageRequest,
    },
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
) -> Result<OpenRepositoryDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || handlers::open_repository(&state, path)).await
}

/// The read-only check Open runs first: a state, and never a registered handle.
/// `url` is the Clone dialog's source URL (T14): with it, a destination that already
/// holds that clone answers `alreadyCloned`, and Open never sends it.
#[tauri::command]
pub(crate) async fn check_location(
    state: State<'_, Arc<AppState>>,
    path: String,
    url: Option<String>,
) -> Result<LocationCheckDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || handlers::check_location(&state, path, url)).await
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
pub(crate) async fn worktree_diff(
    state: State<'_, Arc<AppState>>,
    request: WorktreeDiffRequest,
) -> Result<WorktreeDiffDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || worktree::worktree_diff(&state, request)).await
}

#[tauri::command]
pub(crate) async fn worktree_stage(
    state: State<'_, Arc<AppState>>,
    request: WorktreeStageRequest,
    on_event: Channel<StageEventDto>,
) -> Result<WorktreeStatusDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        commit_ops::worktree_stage(&state, request, |event| {
            // Closing the window does not change the reviewed index action.
            let _ = on_event.send(event);
        })
    })
    .await
}

#[tauri::command]
pub(crate) async fn worktree_discard_preview(
    state: State<'_, Arc<AppState>>,
    request: WorktreeDiscardPreviewRequest,
) -> Result<DiscardPreviewDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || worktree::worktree_discard_preview(&state, request)).await
}

#[tauri::command]
pub(crate) async fn worktree_discard(
    state: State<'_, Arc<AppState>>,
    request: WorktreeDiscardRequest,
    on_event: Channel<StageLockDto>,
) -> Result<DiscardResultDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        commit_ops::worktree_discard(&state, request, |event| {
            let _ = on_event.send(event);
        })
    })
    .await
}

#[tauri::command]
pub(crate) async fn close_repository(
    state: State<'_, Arc<AppState>>,
    repository_id: String,
) -> Result<(), IpcError> {
    handlers::close_repository(state.inner(), repository_id)
}

/// The Recent list of app data, most recent first. Reading never fails: a
/// missing, unreadable or corrupt file is an empty list.
#[tauri::command]
pub(crate) async fn recent_repositories(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<RecentRepositoryDto>, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || Ok(handlers::recent_repositories(&state))).await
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

#[tauri::command]
pub(crate) async fn commit_context(
    state: State<'_, Arc<AppState>>,
    repository_id: String,
    worktree_path_raw: String,
) -> Result<CommitContextDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || commit_ops::commit_context(&state, repository_id, worktree_path_raw)).await
}

#[tauri::command]
pub(crate) async fn commit_preview(
    state: State<'_, Arc<AppState>>,
    repository_id: String,
    worktree_path_raw: String,
    plan: CommitPlanDto,
) -> Result<CommitPreviewDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || commit_ops::commit_preview(&state, repository_id, worktree_path_raw, plan))
        .await
}

/// Answers with the operation id once the commit has started; it runs on its own
/// thread and sends its output and its final result through `on_event`, in order.
/// Starting waits for the agent on a WSL repository, so it runs off the UI thread.
#[tauri::command]
pub(crate) async fn commit(
    state: State<'_, Arc<AppState>>,
    repository_id: String,
    worktree_path_raw: String,
    plan: CommitPlanDto,
    snapshot_token: String,
    on_event: Channel<CommitEventDto>,
) -> Result<CommitStartedDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        commit_ops::commit(
            &state,
            repository_id,
            worktree_path_raw,
            plan,
            snapshot_token,
            move |event| {
                // The window may be gone; the commit itself is not affected.
                let _ = on_event.send(event);
            },
        )
    })
    .await
}

/// Starts the clone and answers with its operation id at once; its output, phases and
/// typed result arrive through `on_event`, in order, the "finished" event last.
/// Refused before anything runs: an unusable plan, a distribution destination (until
/// `T8`), and a destination that already has a clone running.
#[tauri::command]
pub(crate) async fn clone(
    state: State<'_, Arc<AppState>>,
    plan: ClonePlanDto,
    on_event: Channel<CloneEventDto>,
) -> Result<CloneStartedDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        clone_ops::clone(&state, plan, move |event| {
            // The window may be gone; the clone itself is not affected.
            let _ = on_event.send(event);
        })
    })
    .await
}

#[tauri::command]
pub(crate) async fn cancel_clone(
    state: State<'_, Arc<AppState>>,
    operation_id: String,
) -> Result<(), IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || clone_ops::cancel_clone(&state, operation_id)).await
}

/// Accepts exactly the host key the screen showed: its host, port, key type and
/// fingerprint, in the environment whose `known_hosts` is written. Refusals are the
/// answer's own typed outcome, never a write.
#[tauri::command]
pub(crate) async fn accept_host_key(
    state: State<'_, Arc<AppState>>,
    environment: EnvironmentDto,
    host: String,
    port: u16,
    key_type: String,
    fingerprint_sha256: String,
) -> Result<AcceptHostKeyDto, IpcError> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        clone_ops::accept_host_key(
            &state,
            environment,
            host,
            port,
            key_type,
            fingerprint_sha256,
        )
    })
    .await
}

#[tauri::command]
pub(crate) async fn cancel_commit(
    state: State<'_, Arc<AppState>>,
    operation_id: String,
) -> Result<(), IpcError> {
    // Asking a WSL agent to stop a commit waits for its answer.
    let state = Arc::clone(state.inner());
    blocking(move || commit_ops::cancel_commit(&state, operation_id)).await
}

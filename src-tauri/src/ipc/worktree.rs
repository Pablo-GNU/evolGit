//! Working-tree IPC inputs and read-only routes.

use evolgit_core::{CoreError, LocationKind};
use evolgit_wire::{
    diff::{DiffSideDto, WorktreeDiffDto},
    discard::{DiscardPreviewDto, DiscardSelectionDto},
    input::{decode_file_path, decode_worktree_path},
    stage::{StageDirectionDto, StageScopeDto},
};
use serde::{Deserialize, Serialize};

use super::{
    error::IpcError,
    handlers::{AppState, Handle},
};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeDiffRequest {
    pub repository_id: String,
    pub worktree_path_raw: String,
    pub side: DiffSideDto,
    pub path_raw: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeStageRequest {
    pub repository_id: String,
    pub worktree_path_raw: String,
    pub direction: StageDirectionDto,
    pub scope: StageScopeDto,
    pub snapshot_token: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeDiscardPreviewRequest {
    pub repository_id: String,
    pub worktree_path_raw: String,
    pub selection: DiscardSelectionDto,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeDiscardRequest {
    pub repository_id: String,
    pub worktree_path_raw: String,
    pub selection: DiscardSelectionDto,
    /// Opaque executor review bound to the repository, worktree and selection.
    pub review: String,
}

pub fn worktree_diff(
    state: &AppState,
    request: WorktreeDiffRequest,
) -> Result<WorktreeDiffDto, IpcError> {
    let path = decode_worktree_path(&request.worktree_path_raw)?;
    let file = decode_file_path(&request.path_raw)?;
    match state.repository(&request.repository_id)?.handle {
        Handle::Native(repository) => Ok(state
            .service
            .worktree_diff(&repository, &path, request.side.into(), &file)?
            .into()),
        Handle::Wsl { client, remote, .. } => client.worktree_diff(
            &remote,
            &request.worktree_path_raw,
            request.side,
            &request.path_raw,
        ),
    }
}

pub fn worktree_discard_preview(
    state: &AppState,
    request: WorktreeDiscardPreviewRequest,
) -> Result<DiscardPreviewDto, IpcError> {
    let path = decode_worktree_path(&request.worktree_path_raw)?;
    let selection = request.selection.clone().to_request()?;
    match state.repository(&request.repository_id)?.handle {
        Handle::Native(repository)
            if matches!(repository.location, LocationKind::WslUnc { .. }) =>
        {
            Err(CoreError::DiscardUnavailable.into())
        }
        Handle::Native(repository) => Ok(state
            .service
            .worktree_discard_preview(&repository, &path, &selection)?
            .into()),
        Handle::Wsl { client, remote, .. } => {
            client.worktree_discard_preview(&remote, &request.worktree_path_raw, &request.selection)
        }
    }
}

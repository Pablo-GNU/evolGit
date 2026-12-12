//! Working-tree IPC inputs and the read-only diff route.

use evolgit_wire::{
    diff::{DiffSideDto, WorktreeDiffDto},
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

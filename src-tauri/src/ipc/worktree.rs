//! Working-tree IPC inputs and read-only routes.

use evolgit_wire::{
    diff::{DiffSideDto, WorktreeDiffDto},
    discard::{DiscardPreviewDto, DiscardSelectionDto},
    input::{decode_file_path, decode_worktree_path},
    stage::{unknown_stage_snapshot, StageDirectionDto, StageScopeDto},
};
use serde::{Deserialize, Serialize};

use super::{
    commit::{served, Reviewed, Served},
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot_token: Option<String>,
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
    let handle = state.repository(&request.repository_id)?.handle;
    let reviewed = request
        .snapshot_token
        .map(|token| {
            state.commits.snapshot(
                &token,
                &request.repository_id,
                &path,
                unknown_stage_snapshot,
            )
        })
        .transpose()?;
    match handle {
        Handle::Native(repository) => {
            let snapshot = match reviewed {
                Some(Reviewed::Native(snapshot)) => Some(snapshot),
                None => None,
                _ => return Err(unknown_stage_snapshot()),
            };
            Ok(state
                .service
                .reviewed_worktree_diff(
                    &repository,
                    &path,
                    request.side.into(),
                    &file,
                    snapshot.as_ref(),
                )?
                .into())
        }
        Handle::Wsl { client, remote, .. } => {
            let token = match reviewed {
                Some(Reviewed::Agent(token)) => Some(token),
                None => None,
                _ => return Err(unknown_stage_snapshot()),
            };
            client.worktree_diff(
                &remote,
                &request.worktree_path_raw,
                request.side,
                &request.path_raw,
                token.as_deref(),
            )
        }
    }
}

pub fn worktree_discard_preview(
    state: &AppState,
    request: WorktreeDiscardPreviewRequest,
) -> Result<DiscardPreviewDto, IpcError> {
    let path = decode_worktree_path(&request.worktree_path_raw)?;
    let selection = request.selection.clone().to_request()?;
    match served(state.repository(&request.repository_id)?)? {
        Served::Native(repository) => Ok(state
            .service
            .worktree_discard_preview(&repository, &path, &selection)?
            .into()),
        Served::Wsl { client, remote, .. } => {
            client.worktree_discard_preview(&remote, &request.worktree_path_raw, &request.selection)
        }
    }
}

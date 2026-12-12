//! A commit-context token binds HEAD/index, status selection and working bytes
//! to the open repository and worktree. A hunk additionally carries the diff
//! review key; no caller-supplied patch reaches Git.

use std::sync::Arc;

use evolgit_wire::{
    dto::WorktreeStatusDto,
    input::decode_worktree_path,
    stage::{
        unknown_stage_snapshot, StageDirectionDto, StageEventDto, StageEventNotificationDto,
        StageScopeDto, STAGE_EVENT_METHOD,
    },
};
use serde::Deserialize;
use serde_json::Value;

use super::{parse_params, to_value, RepositoryMethods, MAX_OPERATION_ID_BYTES};
use crate::{protocol::RpcError, server::Job};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StageParams {
    repository_id: String,
    worktree_path_raw: String,
    direction: StageDirectionDto,
    scope: StageScopeDto,
    #[serde(alias = "stageReviewToken")]
    snapshot_token: String,
    operation_id: String,
}

impl RepositoryMethods {
    pub fn start_stage(&self, params: Option<Value>) -> Result<Job, RpcError> {
        let StageParams {
            repository_id,
            worktree_path_raw,
            direction,
            scope,
            snapshot_token,
            operation_id,
        } = parse_params(params)?;
        if operation_id.is_empty() || operation_id.len() > MAX_OPERATION_ID_BYTES {
            return Err(RpcError::invalid_params(format!(
                "operationId must be 1 to {MAX_OPERATION_ID_BYTES} bytes"
            )));
        }
        let worktree =
            decode_worktree_path(&worktree_path_raw).map_err(|error| RpcError::from_ipc(&error))?;
        let scope = scope
            .to_scope()
            .map_err(|error| RpcError::from_ipc(&error))?;
        let repository = self.repository(&repository_id)?.clone();
        let snapshot = self
            .commits
            .snapshot(&snapshot_token, &repository_id, &worktree)
            .ok_or_else(|| RpcError::from_ipc(&unknown_stage_snapshot()))?;
        let service = Arc::clone(&self.service);
        Ok(Box::new(move |notify| {
            let status = service
                .worktree_stage(
                    &repository,
                    &worktree,
                    direction.into(),
                    &scope,
                    &snapshot,
                    |event| {
                        let event = StageEventNotificationDto {
                            operation_id: operation_id.clone(),
                            event: StageEventDto::from(event),
                        };
                        if let Ok(params) = serde_json::to_value(event) {
                            notify(STAGE_EVENT_METHOD, params);
                        }
                    },
                )
                .map_err(|error| RpcError::from_core(&error))?;
            to_value(WorktreeStatusDto::from(status))
        }))
    }
}

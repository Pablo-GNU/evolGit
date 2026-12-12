//! Background index actions. A commit-context token binds HEAD/index and the
//! status selection to the open repository and worktree. A hunk additionally
//! carries the diff review key; no caller-supplied patch reaches Git.

use std::sync::Arc;

use evolgit_wire::{
    dto::WorktreeStatusDto,
    error::IpcError,
    input::decode_worktree_path,
    stage::{
        StageDirectionDto, StageEventNotificationDto, StageLockDto, StageScopeDto,
        STAGE_EVENT_METHOD,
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
            .ok_or_else(|| {
                RpcError::from_ipc(&IpcError::new(
                    "stale_snapshot",
                    "The selected changes were not reviewed in this session or have been replaced; review them again before staging or unstaging",
                ))
            })?;
        let service = Arc::clone(&self.service);
        Ok(Box::new(move |notify| {
            let status = service
                .worktree_stage(
                    &repository,
                    &worktree,
                    direction.into(),
                    &scope,
                    &snapshot,
                    |attempt, path| {
                        let event = StageEventNotificationDto {
                            operation_id: operation_id.clone(),
                            event: StageLockDto {
                                attempt: attempt.attempt,
                                max: attempt.max,
                                path: path.to_string_lossy().into_owned(),
                            },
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

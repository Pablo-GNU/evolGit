//! Discard RPC: preview is read-only, and the same core gate prevents execution.

use std::sync::Arc;

use evolgit_wire::{
    discard::{DiscardPreviewDto, DiscardResultDto, DiscardSelectionDto, DISCARD_EVENT_METHOD},
    input::decode_worktree_path,
    stage::{StageEventNotificationDto, StageLockDto},
};
use serde::Deserialize;
use serde_json::Value;

use super::{parse_params, to_value, RepositoryMethods, MAX_OPERATION_ID_BYTES};
use crate::{protocol::RpcError, server::Job};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreviewParams {
    repository_id: String,
    worktree_path_raw: String,
    selection: DiscardSelectionDto,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DiscardParams {
    repository_id: String,
    worktree_path_raw: String,
    selection: DiscardSelectionDto,
    review: String,
    operation_id: String,
}

impl RepositoryMethods {
    pub fn discard_preview(&self, params: Option<Value>) -> Result<Value, RpcError> {
        let PreviewParams {
            repository_id,
            worktree_path_raw,
            selection,
        } = parse_params(params)?;
        let repository = self.repository(&repository_id)?;
        let worktree =
            decode_worktree_path(&worktree_path_raw).map_err(|error| RpcError::from_ipc(&error))?;
        let request = selection
            .to_request()
            .map_err(|error| RpcError::from_ipc(&error))?;
        let preview = self
            .service
            .worktree_discard_preview(repository, &worktree, &request)
            .map_err(|error| RpcError::from_core(&error))?;
        to_value(DiscardPreviewDto::from(preview))
    }

    pub fn start_discard(&self, params: Option<Value>) -> Result<Job, RpcError> {
        let DiscardParams {
            repository_id,
            worktree_path_raw,
            selection,
            review,
            operation_id,
        } = parse_params(params)?;
        if operation_id.is_empty() || operation_id.len() > MAX_OPERATION_ID_BYTES {
            return Err(RpcError::invalid_params(format!(
                "operationId must be 1 to {MAX_OPERATION_ID_BYTES} bytes"
            )));
        }
        let repository = self.repository(&repository_id)?.clone();
        let worktree =
            decode_worktree_path(&worktree_path_raw).map_err(|error| RpcError::from_ipc(&error))?;
        let request = selection
            .to_request()
            .map_err(|error| RpcError::from_ipc(&error))?;
        let service = Arc::clone(&self.service);
        Ok(Box::new(move |notify| {
            let result = service
                .worktree_discard(
                    &repository,
                    &worktree,
                    &request,
                    &review,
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
                            notify(DISCARD_EVENT_METHOD, params);
                        }
                    },
                )
                .map_err(|error| RpcError::from_core(&error))?;
            to_value(DiscardResultDto::from(result))
        }))
    }
}

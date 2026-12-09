//! The commit methods: the same `RepositoryService` code as the native route,
//! run inside the distribution. A snapshot token is agent-side and opaque: it
//! names the HEAD and staged set `commit_context` read, only for that
//! repository and worktree, and the last few reads of a worktree stay valid.
//! `commit` is a background request: it streams `commit/event` notifications
//! and its response is the final outcome (`CommitFinalDto`); refusals found
//! before anything runs (parameters, plan, token, operation id) are answered
//! at once as errors. `cancel_commit` stops a running commit by operation id.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use evolgit_core::WriteSnapshot;
use evolgit_git::{path::GitPath, CancelToken};
use evolgit_wire::{
    commit::{
        CommitContextDto, CommitEventDto, CommitEventNotificationDto, CommitFinalDto,
        CommitPlanDto, CommitPreviewDto, OutputRelay, COMMIT_EVENT_METHOD,
    },
    error::IpcError,
    input::decode_worktree_path,
};
use serde::Deserialize;
use serde_json::Value;

use super::{parse_params, to_value, RepositoryMethods};
use crate::{protocol::RpcError, server::Job};

/// Longest operation id the agent accepts, in bytes.
const MAX_OPERATION_ID_BYTES: usize = 128;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ContextParams {
    repository_id: String,
    worktree_path_raw: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreviewParams {
    repository_id: String,
    worktree_path_raw: String,
    plan: CommitPlanDto,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CommitParams {
    repository_id: String,
    worktree_path_raw: String,
    plan: CommitPlanDto,
    snapshot_token: String,
    operation_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CancelParams {
    operation_id: String,
}

/// Reads of one worktree that stay valid at once, so overlapping reads all keep a
/// token; the snapshot is still checked against the repository when committing.
const REVIEWS_KEPT: usize = 4;

struct Reviewed {
    number: u64,
    repository_id: String,
    worktree: GitPath,
    snapshot: WriteSnapshot,
}

type Operations = Arc<Mutex<HashMap<String, CancelToken>>>;

#[derive(Default)]
pub struct Commits {
    next_token: u64,
    snapshots: HashMap<String, Reviewed>,
    /// Running commits by the operation id the client chose; shared with the jobs.
    operations: Operations,
}

impl Commits {
    pub fn forget_repository(&mut self, repository_id: &str) {
        self.snapshots
            .retain(|_, known| known.repository_id != repository_id);
    }
}

fn running(operations: &Operations) -> MutexGuard<'_, HashMap<String, CancelToken>> {
    // A plain map: a panic elsewhere cannot leave it half-updated.
    operations.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Frees the operation id when the job ends, however it ends.
struct Registered {
    operations: Operations,
    operation_id: String,
}

impl Drop for Registered {
    fn drop(&mut self) {
        running(&self.operations).remove(&self.operation_id);
    }
}

impl RepositoryMethods {
    pub fn commit_context(&mut self, params: Option<Value>) -> Result<Value, RpcError> {
        let ContextParams {
            repository_id,
            worktree_path_raw,
        } = parse_params(params)?;
        let path = decode_worktree_path(&worktree_path_raw).map_err(|e| RpcError::from_ipc(&e))?;
        let context = self
            .service
            .commit_context(self.repository(&repository_id)?, &path)
            .map_err(|error| RpcError::from_core(&error))?;
        let commits = &mut self.commits;
        commits.next_token += 1;
        let token = format!("s{}", commits.next_token);
        commits.snapshots.insert(
            token.clone(),
            Reviewed {
                number: commits.next_token,
                repository_id: repository_id.clone(),
                worktree: path.clone(),
                snapshot: context.snapshot.clone(),
            },
        );
        let mut reads: Vec<_> = (commits.snapshots.iter())
            .filter(|(_, known)| known.repository_id == repository_id && known.worktree == path)
            .map(|(token, known)| (known.number, token.clone()))
            .collect();
        reads.sort();
        for (_, old) in reads.iter().take(reads.len().saturating_sub(REVIEWS_KEPT)) {
            commits.snapshots.remove(old);
        }
        to_value(CommitContextDto::new(context, token))
    }

    pub fn commit_preview(&self, params: Option<Value>) -> Result<Value, RpcError> {
        let PreviewParams {
            repository_id,
            worktree_path_raw,
            plan,
        } = parse_params(params)?;
        let path = decode_worktree_path(&worktree_path_raw).map_err(|e| RpcError::from_ipc(&e))?;
        let plan = plan.to_plan().map_err(|e| RpcError::from_ipc(&e))?;
        let preview = self
            .service
            .commit_preview(self.repository(&repository_id)?, &path, &plan)
            .map_err(|error| RpcError::from_core(&error))?;
        to_value(CommitPreviewDto::from(preview))
    }

    /// Validates the request and returns the job that runs the commit.
    pub fn start_commit(&mut self, params: Option<Value>) -> Result<Job, RpcError> {
        let CommitParams {
            repository_id,
            worktree_path_raw,
            plan,
            snapshot_token,
            operation_id,
        } = parse_params(params)?;
        if operation_id.is_empty() || operation_id.len() > MAX_OPERATION_ID_BYTES {
            return Err(RpcError::invalid_params(format!(
                "operationId must be 1 to {MAX_OPERATION_ID_BYTES} bytes"
            )));
        }
        let path = decode_worktree_path(&worktree_path_raw).map_err(|e| RpcError::from_ipc(&e))?;
        let repository = self.repository(&repository_id)?.clone();
        let plan = plan.to_plan().map_err(|e| RpcError::from_ipc(&e))?;
        let snapshot = self
            .commits
            .snapshots
            .get(&snapshot_token)
            .filter(|known| known.repository_id == repository_id && known.worktree == path)
            .map(|known| known.snapshot.clone())
            .ok_or_else(|| RpcError::from_ipc(&IpcError::unknown_snapshot()))?;
        let cancel = CancelToken::new();
        {
            let mut operations = running(&self.commits.operations);
            if operations.contains_key(&operation_id) {
                return Err(RpcError::invalid_params(
                    "operationId is already running a commit",
                ));
            }
            operations.insert(operation_id.clone(), cancel.clone());
        }
        let registered = Registered {
            operations: Arc::clone(&self.commits.operations),
            operation_id,
        };
        let service = Arc::clone(&self.service);
        Ok(Box::new(move |notify| {
            let emit = |events: Vec<CommitEventDto>| {
                for event in events {
                    let params = CommitEventNotificationDto {
                        operation_id: registered.operation_id.clone(),
                        event,
                    };
                    if let Ok(params) = serde_json::to_value(params) {
                        notify(COMMIT_EVENT_METHOD, params);
                    }
                }
            };
            let mut relay = OutputRelay::new();
            let result = service.commit_with_events(
                &repository,
                &path,
                &plan,
                &snapshot,
                &cancel,
                |event| emit(relay.event(event)),
            );
            emit(relay.finish());
            let result = match result {
                Ok(report) => CommitFinalDto::from_report(report),
                Err(error) => CommitFinalDto::from_error(error),
            };
            // Free the id before the response is written, as the app frees the repository.
            drop(registered);
            to_value(result)
        }))
    }

    pub fn cancel_commit(&self, params: Option<Value>) -> Result<Value, RpcError> {
        let CancelParams { operation_id } = parse_params(params)?;
        running(&self.commits.operations)
            .get(&operation_id)
            .map(|cancel| {
                cancel.cancel();
                Value::Null
            })
            .ok_or_else(|| RpcError::from_ipc(&IpcError::unknown_operation()))
    }

    /// The input ended: stop every running commit.
    pub fn cancel_commits(&self) {
        for cancel in running(&self.commits.operations).values() {
            cancel.cancel();
        }
    }
}

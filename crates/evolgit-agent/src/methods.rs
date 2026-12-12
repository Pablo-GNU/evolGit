//! The read-only repository methods served by the agent: `open_repository`,
//! `list_worktrees`, `worktree_status`, `worktree_diff` and `close_repository`. Parameters are
//! named, with the camelCase keys of the desktop IPC commands; results use the
//! shared wire types, so the IPC fixtures are their contract. The commit methods
//! (`commit_context`, `commit_preview`, `commit`, `cancel_commit`) live in
//! [`commit`], the guarded `worktree_stage` method in [`stage`], the Discard
//! core methods in [`discard`], and the clone methods (`clone`, `cancel_clone`,
//! `accept_host_key`, `path_state`) in [`clone`].

use std::{collections::HashMap, sync::Arc};

use evolgit_core::{Repository, RepositoryService};
use evolgit_wire::{
    diff::{DiffSideDto, WorktreeDiffDto},
    dto::{RepositoryDto, WorktreeDto, WorktreeStatusDto},
    error::IpcError,
    input::{check_repository_path, decode_file_path, decode_worktree_path},
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::RpcError;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenParams {
    path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RepositoryParams {
    repository_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StatusParams {
    repository_id: String,
    worktree_path_raw: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DiffParams {
    repository_id: String,
    worktree_path_raw: String,
    side: DiffSideDto,
    path_raw: String,
    snapshot_token: Option<String>,
}

pub(crate) mod clone;
mod commit;
mod discard;
mod stage;

/// Longest operation id a background request accepts, in bytes.
pub(super) const MAX_OPERATION_ID_BYTES: usize = 128;

/// Open repositories, with ids that are opaque and scoped to this process.
pub struct RepositoryMethods {
    service: Arc<RepositoryService>,
    repos: HashMap<String, Repository>,
    next_id: u64,
    commits: commit::Commits,
}
impl RepositoryMethods {
    pub fn new() -> Self {
        Self {
            service: Arc::new(RepositoryService::new()),
            repos: HashMap::new(),
            next_id: 1,
            commits: commit::Commits::default(),
        }
    }

    pub fn open_repository(&mut self, params: Option<Value>) -> Result<Value, RpcError> {
        let OpenParams { path } = parse_params(params)?;
        check_repository_path(&path).map_err(|error| RpcError::from_ipc(&error))?;
        let repository = self
            .service
            .open_repository(&path)
            .map_err(|error| RpcError::from_core(&error))?;
        let id = format!("r{}", self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| RpcError::internal_error("Repository IDs are exhausted"))?;
        self.repos.insert(id.clone(), repository.clone());
        to_value(RepositoryDto::from_repository(id, repository))
    }

    pub fn list_worktrees(&self, params: Option<Value>) -> Result<Value, RpcError> {
        let RepositoryParams { repository_id } = parse_params(params)?;
        let repository = self.repository(&repository_id)?;
        let entries = self
            .service
            .list_worktrees(repository)
            .map_err(|error| RpcError::from_core(&error))?;
        to_value(
            entries
                .into_iter()
                .map(WorktreeDto::from)
                .collect::<Vec<_>>(),
        )
    }

    pub fn worktree_status(&self, params: Option<Value>) -> Result<Value, RpcError> {
        let StatusParams {
            repository_id,
            worktree_path_raw,
        } = parse_params(params)?;
        let path =
            decode_worktree_path(&worktree_path_raw).map_err(|error| RpcError::from_ipc(&error))?;
        let repository = self.repository(&repository_id)?;
        let status = self
            .service
            .worktree_status(repository, &path)
            .map_err(|error| RpcError::from_core(&error))?;
        to_value(WorktreeStatusDto::from(status))
    }

    pub fn worktree_diff(&self, params: Option<Value>) -> Result<Value, RpcError> {
        let DiffParams {
            repository_id,
            worktree_path_raw,
            side,
            path_raw,
            snapshot_token,
        } = parse_params(params)?;
        let worktree =
            decode_worktree_path(&worktree_path_raw).map_err(|error| RpcError::from_ipc(&error))?;
        let path = decode_file_path(&path_raw).map_err(|error| RpcError::from_ipc(&error))?;
        let repository = self.repository(&repository_id)?;
        let snapshot = snapshot_token
            .map(|token| {
                self.commits
                    .snapshot(&token, &repository_id, &worktree)
                    .ok_or_else(|| {
                        RpcError::from_ipc(&evolgit_wire::stage::unknown_stage_snapshot())
                    })
            })
            .transpose()?;
        let diff = self
            .service
            .reviewed_worktree_diff(repository, &worktree, side.into(), &path, snapshot.as_ref())
            .map_err(|error| RpcError::from_core(&error))?;
        to_value(WorktreeDiffDto::from(diff))
    }

    pub fn close_repository(&mut self, params: Option<Value>) -> Result<Value, RpcError> {
        let RepositoryParams { repository_id } = parse_params(params)?;
        self.repos
            .remove(&repository_id)
            .map(|_| {
                self.commits.forget_repository(&repository_id);
                Value::Null
            })
            .ok_or_else(unknown_repository)
    }

    fn repository(&self, id: &str) -> Result<&Repository, RpcError> {
        self.repos.get(id).ok_or_else(unknown_repository)
    }
}

impl Default for RepositoryMethods {
    fn default() -> Self {
        Self::new()
    }
}

fn unknown_repository() -> RpcError {
    RpcError::from_ipc(&IpcError::unknown_repository())
}

/// Named parameters only: positional, missing, extra or wrongly typed ones
/// are `-32602`.
fn parse_params<T: DeserializeOwned>(params: Option<Value>) -> Result<T, RpcError> {
    match params {
        Some(params @ Value::Object(_)) => serde_json::from_value(params)
            .map_err(|error| RpcError::invalid_params(error.to_string())),
        Some(_) => Err(RpcError::invalid_params("params must be an object")),
        None => Err(RpcError::invalid_params("params are required")),
    }
}

fn to_value(result: impl Serialize) -> Result<Value, RpcError> {
    serde_json::to_value(result).map_err(|error| RpcError::internal_error(error.to_string()))
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use crate::{
        protocol::RpcError,
        server::{AgentHandler, Handler},
    };

    fn call(method: &str, params: Option<Value>) -> Result<Value, RpcError> {
        AgentHandler::default().handle(method, params)
    }

    fn assert_invalid_params(method: &str, params: Option<Value>) {
        let error = call(method, params.clone()).unwrap_err();
        assert_eq!(error.code, -32602, "{method} {params:?}: {}", error.message);
    }

    fn assert_core_code(result: Result<Value, RpcError>, code: &str) {
        let error = result.unwrap_err();
        assert_eq!(error.code, -32000, "{}", error.message);
        assert_eq!(
            error.data,
            Some(json!({ "code": code })),
            "{}",
            error.message
        );
        assert!(!error.message.is_empty());
    }

    /// Every method with the complete set of its parameters.
    fn complete_params() -> [(&'static str, Value); 4] {
        [
            ("open_repository", json!({"path": "/x"})),
            ("list_worktrees", json!({"repositoryId": "r1"})),
            (
                "worktree_status",
                json!({"repositoryId": "r1", "worktreePathRaw": "L3g="}),
            ),
            ("close_repository", json!({"repositoryId": "r1"})),
        ]
    }

    #[test]
    fn missing_params_are_rejected() {
        for (method, params) in complete_params() {
            assert_invalid_params(method, None);
            assert_invalid_params(method, Some(json!({})));
            let Value::Object(fields) = params else {
                unreachable!()
            };
            for key in fields.keys() {
                let mut partial = fields.clone();
                partial.remove(key);
                assert_invalid_params(method, Some(Value::Object(partial)));
            }
        }
    }

    #[test]
    fn positional_params_are_rejected() {
        for method in complete_params().map(|(method, _)| method) {
            assert_invalid_params(method, Some(json!([])));
            assert_invalid_params(method, Some(json!(["/x", "r1", "L3g="])));
        }
    }

    #[test]
    fn extra_params_are_rejected() {
        for (method, params) in complete_params() {
            let Value::Object(mut fields) = params else {
                unreachable!()
            };
            fields.insert("extra".into(), json!(true));
            assert_invalid_params(method, Some(Value::Object(fields)));
        }
    }

    #[test]
    fn wrongly_typed_params_are_rejected() {
        for (method, params) in complete_params() {
            let Value::Object(fields) = params else {
                unreachable!()
            };
            for key in fields.keys() {
                for wrong in [json!(1), json!(null), json!(true), json!(["a"]), json!({})] {
                    let mut typed = fields.clone();
                    typed.insert(key.clone(), wrong);
                    assert_invalid_params(method, Some(Value::Object(typed)));
                }
            }
        }
    }

    #[test]
    fn parameter_names_are_camel_case_only() {
        assert_invalid_params("list_worktrees", Some(json!({"repository_id": "r1"})));
        assert_invalid_params(
            "worktree_status",
            Some(json!({"repositoryId": "r1", "worktree_path_raw": "L3g="})),
        );
        assert_invalid_params("close_repository", Some(json!({"repositoryid": "r1"})));
    }

    #[test]
    fn unknown_repository_ids_use_the_stable_code() {
        for (method, params) in [
            ("list_worktrees", json!({"repositoryId": "r99"})),
            (
                "worktree_status",
                json!({"repositoryId": "r99", "worktreePathRaw": "L3g="}),
            ),
            ("close_repository", json!({"repositoryId": "r99"})),
        ] {
            assert_core_code(call(method, Some(params)), "unknown_repository");
        }
    }

    #[test]
    fn input_limits_match_the_desktop_handlers() {
        let at_limit = format!("/{}", "a".repeat(4095));
        // Within the limit it reaches the core, which reports the missing directory.
        assert_core_code(
            call("open_repository", Some(json!({"path": at_limit}))),
            "invalid_path",
        );
        let too_long = "a".repeat(4097);
        let error = call("open_repository", Some(json!({"path": too_long}))).unwrap_err();
        assert_eq!(error.message, "Repository path exceeds 4096 bytes");

        for raw in ["", "%%%=", "LwA=", &"A".repeat(16388)] {
            assert_core_code(
                call(
                    "worktree_status",
                    Some(json!({"repositoryId": "r1", "worktreePathRaw": raw})),
                ),
                "invalid_path",
            );
        }
        // A valid encoding at the limit gets past validation to the id lookup.
        assert_core_code(
            call(
                "worktree_status",
                Some(json!({"repositoryId": "r1", "worktreePathRaw": "L".repeat(16384)})),
            ),
            "unknown_repository",
        );
    }

    #[test]
    fn relative_and_missing_paths_are_invalid_path() {
        for path in ["relative/path", "", "/evolgit-no-such-directory"] {
            assert_core_code(
                call("open_repository", Some(json!({"path": path}))),
                "invalid_path",
            );
        }
    }

    #[test]
    fn only_the_read_only_methods_and_the_commit_operations_exist() {
        for method in [
            "stage",
            "unstage",
            "commit_all",
            "checkout",
            "fetch",
            "push",
            "open",
            "status",
            "commit/event",
        ] {
            let error = call(method, Some(json!({}))).unwrap_err();
            assert_eq!(error.code, -32601, "{method}");
        }
    }
}

//! The clone methods the agent serves inside its own environment (`T8`, protocol
//! 4): `clone`, `cancel_clone`, `accept_host_key` and the read-only `path_state`.
//!
//! A clone is the same code the native route runs ([`CloneRunner`]): Git with an
//! argument array only, a destination that must be absent or empty, Git's own
//! progress and Stop over the process tree. What is different is whose filesystem
//! and whose `known_hosts` it is: the agent runs inside the distribution, so a
//! clone there writes only there, and an acceptance appends to that environment's
//! own trust store (`D11`). Nothing else is written: no other method exists, and
//! a clone never touches a repository.
//!
//! `clone` is a background request like `commit`: it streams `clone/event`
//! notifications (output and phases, capped by the shared relay) and its response
//! is the typed outcome, which names the destination Git wrote (the app opens the
//! repository and answers the UI, `D5`). Refusals found before anything runs
//! (parameters, operation id, a plan Git cannot run) are answered at once as
//! errors. `cancel_clone` stops a running clone by operation id.
//!
//! `path_state` is the read probe the app's location check needs on this route
//! (`R3-002`): the native check tells a file from a folder that is not there, and
//! the agent's `open_repository` answers both with `invalid_path`, so a check would
//! otherwise report a file as a missing folder.

use std::{
    collections::HashMap,
    fs, io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use evolgit_core::parse_input_path;
use evolgit_git::{AcceptedKey, CancelToken, CloneRunner, SshRemote};
use evolgit_wire::{
    clone::{
        AcceptHostKeyDto, CloneEventDto, CloneEventNotificationDto, CloneEventRelay, ClonePlanDto,
        CloneRunDto, CLONE_EVENT_METHOD,
    },
    dto::PathStateDto,
    environments::EnvironmentDto,
    error::IpcError,
};
use serde::Deserialize;
use serde_json::Value;

use super::{parse_params, to_value, MAX_OPERATION_ID_BYTES};
use crate::{protocol::RpcError, server::Job};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CloneParams {
    plan: ClonePlanDto,
    operation_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CancelParams {
    operation_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AcceptParams {
    host: String,
    port: u16,
    key_type: String,
    fingerprint_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathParams {
    path: String,
}

type Operations = Arc<Mutex<HashMap<String, CancelToken>>>;

/// The clone methods, with the clones running in this agent process.
#[derive(Default)]
pub struct CloneMethods {
    operations: Operations,
    runner: CloneRunner,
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

impl CloneMethods {
    /// Validates the request and returns the job that runs the clone.
    pub fn start_clone(&mut self, params: Option<Value>) -> Result<Job, RpcError> {
        let CloneParams { plan, operation_id } = parse_params(params)?;
        if operation_id.is_empty() || operation_id.len() > MAX_OPERATION_ID_BYTES {
            return Err(RpcError::invalid_params(format!(
                "operationId must be 1 to {MAX_OPERATION_ID_BYTES} bytes"
            )));
        }
        // The plan's own rules, at the boundary: a URL or folder Git cannot be given
        // is refused here, before anything runs.
        let plan = plan.to_plan().map_err(|error| RpcError::from_ipc(&error))?;
        let cancel = CancelToken::new();
        {
            let mut operations = running(&self.operations);
            if operations.contains_key(&operation_id) {
                return Err(RpcError::invalid_params(
                    "operationId is already running a clone",
                ));
            }
            operations.insert(operation_id.clone(), cancel.clone());
        }
        let registered = Registered {
            operations: Arc::clone(&self.operations),
            operation_id,
        };
        let runner = Clone::clone(&self.runner);
        Ok(Box::new(move |notify| {
            let emit = |events: Vec<CloneEventDto>| {
                for event in events {
                    let params = CloneEventNotificationDto {
                        operation_id: registered.operation_id.clone(),
                        event,
                    };
                    if let Ok(params) = serde_json::to_value(params) {
                        notify(CLONE_EVENT_METHOD, params);
                    }
                }
            };
            let mut relay = CloneEventRelay::new();
            let result = runner.clone(&plan, &cancel, |event| {
                emit(relay.event(event));
            });
            emit(relay.finish());
            let result = match result {
                // The agent cannot open a repository the app will use: its answer
                // names the destination Git wrote, and the app opens it (`D5`).
                Ok(outcome) => CloneRunDto::of_outcome(&outcome, EnvironmentDto::Native),
                Err(error) => CloneRunDto::error_of(IpcError::from(error)),
            };
            // Free the id before the response is written, so the next clone may use it.
            drop(registered);
            to_value(result)
        }))
    }

    pub fn cancel_clone(&self, params: Option<Value>) -> Result<Value, RpcError> {
        let CancelParams { operation_id } = parse_params(params)?;
        running(&self.operations)
            .get(&operation_id)
            .map(|cancel| {
                cancel.cancel();
                Value::Null
            })
            .ok_or_else(|| RpcError::from_ipc(&IpcError::unknown_clone_operation()))
    }

    /// The input ended: stop every running clone.
    pub fn cancel_clones(&self) {
        for cancel in running(&self.operations).values() {
            cancel.cancel();
        }
    }

    /// Accepts one host key in this environment's own `known_hosts`: exactly the
    /// key type and fingerprint the screen showed, for the host and port it named.
    /// Nothing is written for a key that is not presented now, for a host whose
    /// known key changed, or when the file cannot be written (`D11`).
    pub fn accept_host_key(&self, params: Option<Value>) -> Result<Value, RpcError> {
        let AcceptParams {
            host,
            port,
            key_type,
            fingerprint_sha256,
        } = parse_params(params)?;
        // The host and port become arguments of this environment's own OpenSSH tools
        // and part of a `known_hosts` line, so they are parsed exactly as the clone's
        // own source was, never trusted as typed.
        let url = format!("ssh://[{host}]:{port}/");
        let remote = SshRemote::parse(&url).map_err(|error| RpcError::from_ipc(&error.into()))?;
        to_value(AcceptHostKeyDto::of(self.runner.accept_host_key(
            &remote,
            &AcceptedKey::new(key_type, fingerprint_sha256),
        )))
    }

    /// What is at a path in this environment: a folder, a file, or nothing. Read
    /// only, and no repository is opened.
    pub fn path_state(&self, params: Option<Value>) -> Result<Value, RpcError> {
        let PathParams { path } = parse_params(params)?;
        let input = parse_input_path(&path).map_err(|error| RpcError::from_core(&error))?;
        let path = std::path::Path::new(input.as_str());
        let state = match fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => PathStateDto::Directory,
            Ok(_) => PathStateDto::File,
            Err(error) if error.kind() == io::ErrorKind::NotFound => PathStateDto::Missing,
            Err(error) => {
                return Err(RpcError::from_ipc(&IpcError::new(
                    "invalid_path",
                    format!("{}: {error}", path.display()),
                )))
            }
        };
        to_value(state)
    }
}

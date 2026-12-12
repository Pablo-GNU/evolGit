//! Wire types of a clone: the plan it sends, the events of the running clone, the
//! typed outcome, and the host-key report and acceptance answer of `T7`. The
//! fixtures in `src-tauri/tests/fixtures/ipc` are their contract.
//!
//! A clone never reports a directory as a repository: [`CloneFinalDto::Cloned`]
//! carries the repository the app opened for it (`D5`). Every other outcome
//! carries the inputs it ran with, so nothing must be retyped, and what it left at
//! the destination.
//!
//! The codes below are stable and pinned in `src-tauri/tests/fixtures/ipc/errors.json`:

use std::path::PathBuf;

use evolgit_core::CoreError;
use evolgit_git::{
    Acceptance, CloneError, CloneEvent, CloneFailure, CloneOutcome, ClonePhase, ClonePlan,
    ClonePlanError, CloneStatus, DestinationAfter, HostKeyReport, HostKeyState, SshError,
};
use serde::{Deserialize, Serialize};

use crate::{
    commit::OutputTailDto,
    dto::{PathDto, RepositoryDto},
    environments::EnvironmentDto,
    error::IpcError,
    input::{MAX_CLONE_FOLDER_BYTES, MAX_CLONE_PARENT_BYTES, MAX_CLONE_SOURCE_BYTES},
    output::{OutputRelay, OutputStreamDto, StreamedOutputDto},
};

/// A clone as the UI sends it: where it reads from and exactly where it writes.
/// The destination path decides the environment that runs Git, never the UI.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClonePlanDto {
    /// The folder Git runs in and creates the clone inside.
    pub parent: String,
    /// One plain folder name: never a path.
    pub folder: String,
    /// The URL Git receives, exactly as typed.
    pub url: String,
}

impl ClonePlanDto {
    /// The typed plan, after the limits of the IPC boundary and the plan's own
    /// rules. A destination that exists and is not empty is refused when the
    /// clone runs: it is filesystem state.
    pub fn to_plan(&self) -> Result<ClonePlan, IpcError> {
        for (length, limit, what) in [
            (self.parent.len(), MAX_CLONE_PARENT_BYTES, "parent folder"),
            (self.url.len(), MAX_CLONE_SOURCE_BYTES, "source URL"),
            (self.folder.len(), MAX_CLONE_FOLDER_BYTES, "folder name"),
        ] {
            if length > limit {
                return Err(IpcError::clone_invalid_plan(format!(
                    "The clone's {what} exceeds {limit} bytes"
                )));
            }
        }
        ClonePlan::new(&self.url, PathBuf::from(&self.parent), &self.folder).map_err(IpcError::from)
    }

    /// The plan an outcome carries back, as it was run.
    pub fn of_plan(plan: &ClonePlan) -> Self {
        Self {
            parent: plan.parent.to_string_lossy().into_owned(),
            folder: plan.folder.clone(),
            url: plan.source.url.clone(),
        }
    }
}

/// The stable code of a failure kind, for the IPC layer.
pub fn failure_code(failure: CloneFailure) -> &'static str {
    match failure {
        CloneFailure::Authentication => "clone_authentication_failed",
        CloneFailure::Network => "clone_network_unreachable",
        CloneFailure::NotFound => "clone_repository_not_found",
        CloneFailure::DestinationExists => "clone_destination_not_empty",
        // The environment refused the key Git saw; the screen's confirmation is the
        // way to trust it (a changed key never is).
        CloneFailure::HostKey => "clone_host_key_unknown",
        CloneFailure::ExternalHostTrust => "clone_host_key_external_trust_required",
        // A kind a newer core adds is reported as a plain failure, never as a success.
        _ => "clone_failed",
    }
}

impl From<ClonePlanError> for IpcError {
    fn from(error: ClonePlanError) -> Self {
        match error {
            ClonePlanError::DestinationExists { path } => Self::new(
                "clone_destination_not_empty",
                format!(
                    "{} already exists and is not an empty directory; nothing was overwritten",
                    path.display()
                ),
            ),
            other => Self::clone_invalid_plan(other.to_string()),
        }
    }
}

impl From<SshError> for IpcError {
    fn from(error: SshError) -> Self {
        let code = match &error {
            SshError::ChangedKey { .. } => "clone_host_key_changed",
            SshError::ExternalTrustRequired => "clone_host_key_external_trust_required",
            SshError::GitSshConfigUnreadable => "clone_host_key_git_config_unreadable",
            SshError::ReviewStale => "clone_host_key_review_stale",
            SshError::FingerprintMismatch { .. } => "clone_host_key_fingerprint_mismatch",
            SshError::NoKnownHostsFile | SshError::KnownHostsWrite { .. } => {
                "clone_host_key_write_failed"
            }
            // A source or host this module refuses is an input the clone cannot be run
            // with, not a check that failed: it keeps the plan's own code and hint
            // (`T7`).
            SshError::InvalidUrl { .. } | SshError::NotApplicable { .. } => "invalid_clone_plan",
            // The host could not be reached: what to check is the network, not this
            // environment's tools, so it carries what the clone's own network
            // failures carry and keeps that hint (`T7`).
            SshError::Timeout { .. } | SshError::Unreachable { .. } => "clone_network_unreachable",
            // The key could not be read: a tool that is missing, failed or could not be
            // started, and the message names the tool and what it said. `SshError`
            // may gain kinds, and a check that could not be made is the safe answer.
            _ => "clone_host_key_check_failed",
        };
        Self::new(code, error.to_string())
    }
}

impl From<CloneError> for IpcError {
    fn from(error: CloneError) -> Self {
        match error {
            CloneError::Plan(error) => error.into(),
            CloneError::Destination { path, message, .. } => Self::new(
                "clone_failed",
                format!("Cannot use the destination {}: {message}", path.display()),
            ),
            CloneError::Ssh(error) => error.into(),
            // A Git that is missing or too old keeps the code (and the message) the
            // app already explains.
            CloneError::Git(error) => CoreError::from(error).into(),
            _ => Self::new("clone_failed", error.to_string()),
        }
    }
}

/// The phases the Clone dialog shows, in the order Git runs them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClonePhaseDto {
    Counting,
    Compressing,
    Receiving,
    ResolvingDeltas,
    UpdatingFiles,
}

impl From<ClonePhase> for ClonePhaseDto {
    fn from(phase: ClonePhase) -> Self {
        match phase {
            ClonePhase::Counting => Self::Counting,
            ClonePhase::Compressing => Self::Compressing,
            ClonePhase::Receiving => Self::Receiving,
            ClonePhase::ResolvingDeltas => Self::ResolvingDeltas,
            ClonePhase::UpdatingFiles => Self::UpdatingFiles,
        }
    }
}

/// One message of a running clone, in order. `Finished` is always the last, and
/// it is sent once.
#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "event",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CloneEventDto {
    Output {
        /// Counts the output events of this clone from 0.
        seq: u64,
        stream: OutputStreamDto,
        text: String,
    },
    /// Streaming stopped after this many bytes; a failed clone still carries the
    /// tail of its output.
    OutputCapped { limit_bytes: usize },
    /// A phase of Git's own progress advanced.
    Phase {
        phase: ClonePhaseDto,
        percent: u8,
        /// The `done` and `total` counts Git printed in parentheses, when it did.
        #[serde(skip_serializing_if = "Option::is_none")]
        done: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        total: Option<u64>,
    },
    /// The one terminal event. The result is boxed because it is sent once and is
    /// much larger than the events that precede it.
    Finished { result: Box<CloneFinalDto> },
}

impl From<StreamedOutputDto> for CloneEventDto {
    fn from(output: StreamedOutputDto) -> Self {
        match output {
            StreamedOutputDto::Output { seq, stream, text } => Self::Output { seq, stream, text },
            StreamedOutputDto::OutputCapped { limit_bytes } => Self::OutputCapped { limit_bytes },
        }
    }
}

/// Turns a running clone's events into wire events: the child's output through the
/// shared relay ([`OutputRelay`]), whole characters only, numbered and capped like
/// the commit path, and Git's phases as they arrive.
pub struct CloneEventRelay(OutputRelay);

impl Default for CloneEventRelay {
    fn default() -> Self {
        Self::new()
    }
}

impl CloneEventRelay {
    pub fn new() -> Self {
        Self(OutputRelay::new())
    }

    pub fn with_cap(cap: usize) -> Self {
        Self(OutputRelay::with_cap(cap))
    }

    /// The events one [`CloneEvent`] of the core stands for.
    pub fn event(&mut self, event: CloneEvent) -> Vec<CloneEventDto> {
        match event {
            CloneEvent::Output(chunk) => self.0.push(chunk).into_iter().map(Into::into).collect(),
            CloneEvent::Phase(update) => vec![Self::phase(update)],
        }
    }

    fn phase(update: evolgit_git::PhaseUpdate) -> CloneEventDto {
        let (done, total) = match update.items {
            Some((done, total)) => (Some(done), Some(total)),
            None => (None, None),
        };
        CloneEventDto::Phase {
            phase: update.phase.into(),
            percent: update.percent,
            done,
            total,
        }
    }

    /// The characters still held when Git ended, which will never be completed.
    pub fn finish(&mut self) -> Vec<CloneEventDto> {
        self.0.finish().into_iter().map(Into::into).collect()
    }
}

/// What is at the destination once the clone ended.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DestinationAfterDto {
    /// Nothing is there: it was absent and was removed, or was never created.
    Nothing,
    /// An empty directory is there: the destination existed empty before and was
    /// kept, emptied of the partial clone.
    EmptyDirectory,
    /// Removing what the clone created failed; the folder is left at the destination.
    Partial {
        /// How many top-level entries remain inside it.
        entries: usize,
        cleanup_error: String,
    },
    /// Git finished: the destination holds the clone it wrote.
    Cloned,
}

impl From<DestinationAfter> for DestinationAfterDto {
    fn from(after: DestinationAfter) -> Self {
        match after {
            DestinationAfter::Nothing => Self::Nothing,
            DestinationAfter::EmptyDirectory => Self::EmptyDirectory,
            DestinationAfter::Cloned => Self::Cloned,
            DestinationAfter::Partial {
                entries,
                cleanup_error,
            } => Self::Partial {
                entries,
                cleanup_error,
            },
        }
    }
}

/// The inputs a clone ran with, and what it left at the destination: a failure or
/// a stop never loses the URL or the folder the user chose.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneInputsDto {
    pub plan: ClonePlanDto,
    pub destination: PathDto,
    pub disk: DestinationAfterDto,
}

/// How a clone ended. Only `Cloned` means a repository: it carries the one the app
/// opened (`D5`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CloneFinalDto {
    /// Git finished and the app opened the repository it wrote; it is recorded in
    /// the Recent list.
    Cloned {
        repository: RepositoryDto,
        destination: PathDto,
    },
    /// Nothing ran: the destination environment does not know the host key of the
    /// SSH source. The report carries what the confirmation screen shows.
    HostKeyRequired { report: HostKeyReportDto },
    /// Nothing ran: the environment knows a different key for that host. It is never
    /// accepted from here.
    HostKeyChanged { report: HostKeyReportDto },
    /// Git ran and refused or failed; the destination was left as it was.
    Failed {
        /// One of [`failure_code`]'s codes.
        code: String,
        /// Git's exit code; absent when a signal ended it.
        #[serde(skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        output: OutputTailDto,
        #[serde(flatten)]
        inputs: CloneInputsDto,
    },
    /// Stop ended the process tree; the destination was left as it was.
    Cancelled {
        #[serde(flatten)]
        inputs: CloneInputsDto,
    },
    /// Stop left part of Git's process tree alive; the destination was returned to
    /// how it was, but the survivors may still write.
    CancelIncomplete {
        #[serde(flatten)]
        inputs: CloneInputsDto,
    },
    /// Refused before anything ran, or finished without a usable repository;
    /// `code` is a stable IPC error code.
    Error { code: String, message: String },
}

impl CloneFinalDto {
    /// The IPC answer for a run the agent reported: the same outcome, with the app's
    /// own spelling of the inputs (it names the destination the user chose, not the
    /// distribution's path) and the environment the app asked about. A run the agent
    /// finished at [`CloneRunDto::Cloned`] is [`CloneFinalDto::cloned`] once the app
    /// has opened the repository; reaching that arm here is a caller's mistake.
    pub fn of_run(run: CloneRunDto, environment: EnvironmentDto, inputs: CloneInputsDto) -> Self {
        match run {
            CloneRunDto::Cloned { .. } => Self::Error {
                code: "internal_error".into(),
                message: "A finished clone is reported after the app opened the repository".into(),
            },
            CloneRunDto::HostKeyRequired { report } => Self::HostKeyRequired {
                report: report.with_environment(environment),
            },
            CloneRunDto::HostKeyChanged { report } => Self::HostKeyChanged {
                report: report.with_environment(environment),
            },
            CloneRunDto::Failed {
                code,
                exit_code,
                output,
                ..
            } => Self::Failed {
                code,
                exit_code,
                output,
                inputs,
            },
            CloneRunDto::Cancelled { .. } => Self::Cancelled { inputs },
            CloneRunDto::CancelIncomplete { .. } => Self::CancelIncomplete { inputs },
            CloneRunDto::Error { code, message } => Self::Error { code, message },
        }
    }

    /// The result of a clone that ended before a repository was opened. A
    /// [`CloneStatus::Cloned`] clone is [`CloneFinalDto::cloned`] once the app has
    /// opened it; reaching that arm here is a caller's mistake, never a result.
    pub fn of_outcome(outcome: &CloneOutcome, environment: EnvironmentDto) -> Self {
        let inputs = inputs_of(outcome);
        Self::of_run(
            CloneRunDto::of_outcome(outcome, environment.clone()),
            environment,
            inputs,
        )
    }

    /// A finished clone, with the repository the app opened for it.
    pub fn cloned(repository: RepositoryDto, destination: PathDto) -> Self {
        Self::Cloned {
            repository,
            destination,
        }
    }

    /// A clone refused or failed outside Git; `code` is a stable IPC error code.
    pub fn error_of(error: IpcError) -> Self {
        Self::Error {
            code: error.code,
            message: error.message,
        }
    }
}

/// The inputs a clone ran with, as the side that ran it reported them.
fn inputs_of(outcome: &CloneOutcome) -> CloneInputsDto {
    CloneInputsDto {
        plan: ClonePlanDto::of_plan(&outcome.plan),
        destination: PathDto::of_path(&outcome.destination),
        disk: outcome.disk.clone().into(),
    }
}

/// One clone as the agent inside a distribution reports it: the same outcome the
/// native route answers with, except that a clone Git finished names the
/// destination it wrote instead of a repository, because only the app opens one
/// (`D5`). The client answers `AgentClient::wait_clone` with this and the app
/// answers the UI with [`CloneFinalDto`].
#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CloneRunDto {
    /// Git finished: this destination holds the clone it wrote. Nothing here calls
    /// it a repository; the app opens it first.
    Cloned {
        #[serde(flatten)]
        inputs: CloneInputsDto,
    },
    /// Nothing ran: the environment does not know the host key of the SSH source.
    HostKeyRequired { report: HostKeyReportDto },
    /// Nothing ran: the environment knows a different key for that host.
    HostKeyChanged { report: HostKeyReportDto },
    /// Git ran and refused or failed; the destination was left as it was.
    Failed {
        /// One of [`failure_code`]'s codes.
        code: String,
        /// Git's exit code; absent when a signal ended it.
        #[serde(skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        output: OutputTailDto,
        #[serde(flatten)]
        inputs: CloneInputsDto,
    },
    /// Stop ended the process tree; the destination was left as it was.
    Cancelled {
        #[serde(flatten)]
        inputs: CloneInputsDto,
    },
    /// Stop left part of Git's process tree alive; the destination was returned to
    /// how it was, but the survivors may still write.
    CancelIncomplete {
        #[serde(flatten)]
        inputs: CloneInputsDto,
    },
    /// Refused before anything ran; `code` is a stable IPC error code.
    Error { code: String, message: String },
}

impl CloneRunDto {
    /// The outcome of a clone that ran, as the agent reports it. `environment` is
    /// what the agent can say about itself: the app names the distribution it asked.
    pub fn of_outcome(outcome: &CloneOutcome, environment: EnvironmentDto) -> Self {
        let inputs = || inputs_of(outcome);
        match &outcome.status {
            CloneStatus::Cloned => Self::Cloned { inputs: inputs() },
            CloneStatus::Failed { failure, code } => Self::Failed {
                code: failure_code(*failure).into(),
                exit_code: *code,
                output: output_tail(&outcome.output),
                inputs: inputs(),
            },
            CloneStatus::Cancelled => Self::Cancelled { inputs: inputs() },
            CloneStatus::CancelIncomplete => Self::CancelIncomplete { inputs: inputs() },
            CloneStatus::HostKeyRequired { report } => Self::HostKeyRequired {
                report: HostKeyReportDto::of(report, environment),
            },
            CloneStatus::HostKeyChanged { report } => Self::HostKeyChanged {
                report: HostKeyReportDto::of(report, environment),
            },
        }
    }

    /// A clone refused before anything ran; `code` is a stable IPC error code.
    pub fn error_of(error: IpcError) -> Self {
        Self::Error {
            code: error.code,
            message: error.message,
        }
    }
}

fn output_tail(output: &evolgit_git::RetainedOutput) -> OutputTailDto {
    OutputTailDto {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        truncated: output.truncated,
    }
}

/// What the environment knows about the host key of the source.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostKeyStateDto {
    Known,
    Unknown,
    Changed,
}

impl From<HostKeyState> for HostKeyStateDto {
    fn from(state: HostKeyState) -> Self {
        match state {
            HostKeyState::Known => Self::Known,
            HostKeyState::Unknown => Self::Unknown,
            HostKeyState::Changed => Self::Changed,
        }
    }
}

/// One key the server presented, as the screen shows it. The key material stays in
/// the core: an acceptance carries the fingerprint the user saw, never the key.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshKeyDto {
    /// As OpenSSH names it, for example `ssh-ed25519`.
    pub key_type: String,
    /// `SHA256:…` as `ssh-keygen -lf -` prints it.
    pub fingerprint_sha256: String,
}

/// What the host-key confirmation shows, and the file an acceptance would write.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyReportDto {
    /// The host `ssh` uses for `known_hosts`, after its own configuration.
    pub host: String,
    pub port: u16,
    /// The user in the clone URL, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    pub state: HostKeyStateDto,
    /// Every key presented, one per key type.
    pub keys: Vec<SshKeyDto>,
    /// The environment whose `known_hosts` an acceptance writes.
    pub environment: EnvironmentDto,
    /// That `known_hosts`, absent when the environment names none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known_hosts: Option<PathDto>,
}

impl HostKeyReportDto {
    /// The same report, named for the environment the app asked about: an agent
    /// reports its own environment as the one it runs in, and only the app knows
    /// the distribution's name (`D11`).
    pub fn with_environment(mut self, environment: EnvironmentDto) -> Self {
        self.environment = environment;
        self
    }

    pub fn of(report: &HostKeyReport, environment: EnvironmentDto) -> Self {
        Self {
            host: report.host.clone(),
            port: report.port,
            user: report.user.clone(),
            state: report.state.into(),
            keys: report
                .keys
                .iter()
                .map(|key| SshKeyDto {
                    key_type: key.key_type.clone(),
                    fingerprint_sha256: key.fingerprint_sha256.clone(),
                })
                .collect(),
            environment,
            known_hosts: report.user_known_hosts.as_deref().map(PathDto::of_path),
        }
    }
}

/// The answer of accepting one host key: it was written, it was already trusted, or
/// why nothing was written.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AcceptHostKeyDto {
    /// Appended to this `known_hosts`; existing lines were untouched.
    Written { path: PathDto },
    /// The key is already trusted; nothing was written.
    AlreadyKnown,
    /// A typed refusal: `code` is a stable IPC error code, and nothing was written.
    Refused { code: String, message: String },
}

impl AcceptHostKeyDto {
    pub fn of(result: Result<Acceptance, SshError>) -> Self {
        match result {
            Ok(Acceptance::AlreadyKnown) => Self::AlreadyKnown,
            Ok(Acceptance::Written { path }) => Self::Written {
                path: PathDto::of_path(&path),
            },
            Err(error) => {
                let refused = IpcError::from(error);
                Self::Refused {
                    code: refused.code,
                    message: refused.message,
                }
            }
        }
    }
}

/// What `clone` answers at once; the rest arrives as [`CloneEventDto`]s.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneStartedDto {
    pub operation_id: String,
}

/// The JSON-RPC notification method with which the agent streams a running
/// clone's events; its `params` are a [`CloneEventNotificationDto`].
pub const CLONE_EVENT_METHOD: &str = "clone/event";

/// The `params` of a `clone/event` notification of the agent: the event, which is
/// never `Finished` (that is the answer to `clone`), and the clone it belongs to.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneEventNotificationDto {
    pub operation_id: String,
    #[serde(flatten)]
    pub event: CloneEventDto,
}

#[cfg(test)]
mod tests;

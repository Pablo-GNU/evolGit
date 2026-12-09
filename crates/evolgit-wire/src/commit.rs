//! Wire types of the commit editor: the context it reads, the plan it sends,
//! the preview, and the events and final result of a running commit. The
//! fixtures in `src-tauri/tests/fixtures/ipc` are their contract, for the
//! native route and for the agent's.

use evolgit_core::{
    commit_context::{CommitContext, IdentityUnset, StagedCounts, StagedSummary},
    CommitEvent, CommitPreview, CommitReport, CommitResult, CoreError, HeadSnapshot, SnapshotDrift,
};
use evolgit_git::{
    path::GitPath,
    runner::{GpgFormat, SigningConfig, TipCommit},
    CoAuthor, CommitMode, CommitPlan, OutputChunk, OutputStream, PlanError, RetainedOutput,
    Signing,
};
use serde::{Deserialize, Serialize};

use crate::{
    dto::{BranchDto, BranchHeadDto, FileChangeDto, PathDto},
    error::IpcError,
    input::{MAX_COMMIT_MESSAGE_BYTES, MAX_CO_AUTHORS, MAX_CO_AUTHOR_BYTES},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommitModeDto {
    New,
    Amend,
    /// `--amend --only`: a new message and the same tree.
    Reword,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SigningDto {
    /// No flag: follow Git's configuration.
    FollowConfig,
    Sign,
    NoSign,
}

/// What the UI sends to preview or run a commit. Validated again in Rust.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommitPlanDto {
    pub message: String,
    pub mode: CommitModeDto,
    pub reset_author: bool,
    pub skip_hooks: bool,
    pub sign_off: bool,
    pub signing: SigningDto,
    pub allow_empty: bool,
    /// Each `Name <email>`.
    pub co_authors: Vec<String>,
}

impl CommitPlanDto {
    /// The typed plan, after the limits of the IPC boundary and the plan's own rules.
    pub fn to_plan(&self) -> Result<CommitPlan, IpcError> {
        if self.message.len() > MAX_COMMIT_MESSAGE_BYTES {
            return Err(IpcError::invalid_commit_plan(format!(
                "The commit message exceeds {MAX_COMMIT_MESSAGE_BYTES} bytes"
            )));
        }
        if self.co_authors.len() > MAX_CO_AUTHORS {
            return Err(IpcError::invalid_commit_plan(format!(
                "A commit takes at most {MAX_CO_AUTHORS} co-authors"
            )));
        }
        let invalid = |index| CoreError::InvalidCommitPlan(PlanError::InvalidCoAuthor { index });
        let mut co_authors = Vec::with_capacity(self.co_authors.len());
        for (index, text) in self.co_authors.iter().enumerate() {
            if text.len() > MAX_CO_AUTHOR_BYTES {
                return Err(invalid(index).into());
            }
            co_authors.push(CoAuthor::parse(text).map_err(|_| invalid(index))?);
        }
        let plan = CommitPlan {
            message: self.message.clone(),
            mode: match self.mode {
                CommitModeDto::New => CommitMode::New,
                CommitModeDto::Amend => CommitMode::Amend,
                CommitModeDto::Reword => CommitMode::Reword,
            },
            reset_author: self.reset_author,
            skip_hooks: self.skip_hooks,
            sign_off: self.sign_off,
            signing: match self.signing {
                SigningDto::FollowConfig => Signing::FollowConfig,
                SigningDto::Sign => Signing::Sign,
                SigningDto::NoSign => Signing::NoSign,
            },
            allow_empty: self.allow_empty,
            co_authors,
        };
        plan.validate().map_err(CoreError::InvalidCommitPlan)?;
        Ok(plan)
    }
}

/// What `commit_context` answers: everything the editor shows, and the
/// opaque token to send back with `commit`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitContextDto {
    pub branch: BranchDto,
    pub staged: StagedSummaryDto,
    /// The commit an amend would replace; absent on an unborn branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tip: Option<TipCommitDto>,
    pub identity: IdentityDto,
    pub signing: SigningConfigDto,
    /// Names the HEAD and staged set shown here; `commit` refuses anything else.
    pub snapshot_token: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StagedSummaryDto {
    pub files: Vec<FileChangeDto>,
    pub counts: StagedCountsDto,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedCountsDto {
    pub total: usize,
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
    pub renamed: usize,
    pub copied: usize,
    pub type_changed: usize,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TipCommitDto {
    pub sha: String,
    pub subject: String,
    pub body: String,
    /// The tip is on the branch's upstream (amending it needs a force push).
    pub published: bool,
}

/// Git's identity, or the `identity_unset` problem with how to fix it.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum IdentityDto {
    Ok {
        name: String,
        email: String,
    },
    Unset {
        /// Always `identity_unset`: the code a commit attempt is refused with.
        code: String,
        message: String,
        missing_name: bool,
        missing_email: bool,
    },
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SigningConfigDto {
    pub gpgsign: bool,
    pub format: GpgFormatDto,
    pub has_signing_key: bool,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum GpgFormatDto {
    OpenPgp,
    X509,
    Ssh,
    /// A `gpg.format` this build does not know.
    Other {
        value: String,
    },
}

impl CommitContextDto {
    pub fn new(context: CommitContext, snapshot_token: String) -> Self {
        Self {
            branch: context.branch.into(),
            staged: context.staged.into(),
            tip: context.tip.map(Into::into),
            identity: match context.identity {
                Ok(identity) => IdentityDto::Ok {
                    name: identity.name,
                    email: identity.email,
                },
                Err(unset) => unset.into(),
            },
            signing: context.signing.into(),
            snapshot_token,
        }
    }
}

impl From<StagedSummary> for StagedSummaryDto {
    fn from(summary: StagedSummary) -> Self {
        let StagedCounts {
            total,
            added,
            modified,
            deleted,
            renamed,
            copied,
            type_changed,
        } = summary.counts;
        Self {
            files: summary.files.into_iter().map(Into::into).collect(),
            counts: StagedCountsDto {
                total,
                added,
                modified,
                deleted,
                renamed,
                copied,
                type_changed,
            },
        }
    }
}

impl From<TipCommit> for TipCommitDto {
    fn from(tip: TipCommit) -> Self {
        Self {
            sha: tip.sha,
            subject: tip.subject,
            body: tip.body,
            published: tip.published,
        }
    }
}

impl From<IdentityUnset> for IdentityDto {
    fn from(unset: IdentityUnset) -> Self {
        Self::Unset {
            code: CoreError::from(unset).code().into(),
            message: unset.to_string(),
            missing_name: unset.missing_name,
            missing_email: unset.missing_email,
        }
    }
}

impl From<SigningConfig> for SigningConfigDto {
    fn from(config: SigningConfig) -> Self {
        Self {
            gpgsign: config.gpgsign,
            format: match config.format {
                GpgFormat::OpenPgp => GpgFormatDto::OpenPgp,
                GpgFormat::X509 => GpgFormatDto::X509,
                GpgFormat::Ssh => GpgFormatDto::Ssh,
                GpgFormat::Other(value) => GpgFormatDto::Other { value },
            },
            has_signing_key: config.has_signing_key,
        }
    }
}

/// What `commit_preview` answers, for display only: nothing runs it.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CommitPreviewDto {
    /// `git ...` with shell-style quoting.
    pub command: String,
    /// What goes to Git's stdin: the message with its co-author lines.
    pub message: String,
}

impl From<CommitPreview> for CommitPreviewDto {
    fn from(preview: CommitPreview) -> Self {
        Self {
            command: preview.command,
            message: preview.message,
        }
    }
}

/// What `commit` answers at once; the rest arrives as [`CommitEventDto`]s.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitStartedDto {
    pub operation_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OutputStreamDto {
    Stdout,
    Stderr,
}

/// One message of a running commit, in order. `Finished` is always the last.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "event",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CommitEventDto {
    Output {
        /// Counts the output events of this commit from 0.
        seq: u64,
        stream: OutputStreamDto,
        text: String,
    },
    /// Streaming stopped after this many bytes; a failed commit still
    /// carries the tail of the output.
    OutputCapped {
        limit_bytes: usize,
    },
    /// `index.lock` exists: attempt `attempt` of `max` to find it gone. The
    /// last is followed by the `index_locked` refusal; the file is never removed.
    WaitingForLock {
        attempt: u32,
        max: u32,
        path: String,
    },
    Finished {
        result: CommitFinalDto,
    },
}

/// The JSON-RPC notification method with which the agent streams a running
/// commit's events; its `params` are a [`CommitEventNotificationDto`].
pub const COMMIT_EVENT_METHOD: &str = "commit/event";

/// The `params` of a `commit/event` notification of the agent: the event, which
/// is never `Finished` (that is the response to `commit`), and the commit it
/// belongs to.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitEventNotificationDto {
    pub operation_id: String,
    #[serde(flatten)]
    pub event: CommitEventDto,
}

/// HEAD after the run. `Unreadable`: Git could not be asked.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum HeadDto {
    Commit { oid: String },
    Unborn,
    Unreadable,
}

impl From<Result<Option<String>, CoreError>> for HeadDto {
    fn from(head: Result<Option<String>, CoreError>) -> Self {
        match head {
            Ok(Some(oid)) => Self::Commit { oid },
            Ok(None) => Self::Unborn,
            Err(_) => Self::Unreadable,
        }
    }
}

/// The tail Git and the hooks left, capped by the runner.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OutputTailDto {
    pub stdout: String,
    pub stderr: String,
    /// Older bytes were dropped.
    pub truncated: bool,
}

impl From<RetainedOutput> for OutputTailDto {
    fn from(output: RetainedOutput) -> Self {
        Self {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            truncated: output.truncated,
        }
    }
}

/// How a commit ended.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CommitFinalDto {
    Committed {
        head: HeadDto,
        /// Cancel was requested but part of the process tree may still run.
        cancel_incomplete: bool,
        /// A reword was committed but the tree could not be read afterwards, so
        /// whether a hook changed it is unknown.
        tree_check_failed: bool,
    },
    /// Git or a hook refused. `code` is the exit code; absent when a signal ended Git.
    Failed {
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        output: OutputTailDto,
    },
    Cancelled {
        head: HeadDto,
        /// Absent when HEAD could not be read.
        #[serde(skip_serializing_if = "Option::is_none")]
        head_moved: Option<bool>,
        /// The staged set differs from the review (a hook staged files);
        /// absent when it could not be read.
        #[serde(skip_serializing_if = "Option::is_none")]
        index_changed: Option<bool>,
    },
    /// Cancel left part of the process tree alive.
    CancelIncomplete {
        head: HeadDto,
        #[serde(skip_serializing_if = "Option::is_none")]
        head_moved: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        index_changed: Option<bool>,
    },
    /// A reword committed but a hook changed the tree. Nothing is undone.
    RewordChangedTree { new_head: String },
    /// Refused or failed before a commit result existed; `code` is a stable IPC error code.
    Error {
        code: String,
        message: String,
        /// `index_locked`: the lock file that was never touched.
        #[serde(skip_serializing_if = "Option::is_none")]
        lock_path: Option<String>,
        /// `stale_snapshot`: what changed since the review.
        #[serde(skip_serializing_if = "Option::is_none")]
        drift: Option<Box<SnapshotDriftDto>>,
    },
}

impl CommitFinalDto {
    pub fn from_report(report: CommitReport) -> Self {
        let index_changed = report.index_changed;
        match report.result {
            CommitResult::Committed {
                head,
                cancel_incomplete,
            } => Self::Committed {
                head: head.into(),
                cancel_incomplete,
                tree_check_failed: report.tree_check_failed,
            },
            CommitResult::Failed { code } => Self::Failed {
                code,
                output: report.output.into(),
            },
            CommitResult::Cancelled { head, head_moved } => Self::Cancelled {
                head: head.into(),
                head_moved,
                index_changed,
            },
            CommitResult::CancelIncomplete { head, head_moved } => Self::CancelIncomplete {
                head: head.into(),
                head_moved,
                index_changed,
            },
            CommitResult::RewordChangedTree { new_head } => Self::RewordChangedTree { new_head },
        }
    }

    /// A commit that could not finish for a reason outside Git (the agent failed).
    pub fn from_ipc_error(error: IpcError) -> Self {
        Self::Error {
            code: error.code,
            message: error.message,
            lock_path: None,
            drift: None,
        }
    }

    pub fn from_error(error: CoreError) -> Self {
        let (lock_path, drift) = match &error {
            CoreError::IndexLocked { lock_path } => {
                (Some(lock_path.to_string_lossy().into_owned()), None)
            }
            CoreError::StaleSnapshot { drift } => {
                (None, Some(Box::new(SnapshotDriftDto::from(&**drift))))
            }
            _ => (None, None),
        };
        Self::Error {
            code: error.code().into(),
            message: error.to_string(),
            lock_path,
            drift,
        }
    }
}

/// What differs between the reviewed HEAD and staged set and the current ones.
#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotDriftDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<HeadChangeDto>,
    pub staged_added: Vec<PathDto>,
    pub staged_removed: Vec<PathDto>,
    pub staged_changed: Vec<PathDto>,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HeadChangeDto {
    pub before: HeadSnapshotDto,
    pub after: HeadSnapshotDto,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HeadSnapshotDto {
    pub head: BranchHeadDto,
    /// Absent on an unborn branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oid: Option<String>,
}

impl From<&HeadSnapshot> for HeadSnapshotDto {
    fn from(snapshot: &HeadSnapshot) -> Self {
        Self {
            head: snapshot.head.clone().into(),
            oid: snapshot.oid.clone(),
        }
    }
}

impl From<&SnapshotDrift> for SnapshotDriftDto {
    fn from(drift: &SnapshotDrift) -> Self {
        let paths = |paths: &[GitPath]| paths.iter().cloned().map(PathDto::from).collect();
        Self {
            head: drift.head.as_ref().map(|change| HeadChangeDto {
                before: (&change.before).into(),
                after: (&change.after).into(),
            }),
            staged_added: paths(&drift.staged_added),
            staged_removed: paths(&drift.staged_removed),
            staged_changed: paths(&drift.staged_changed),
        }
    }
}

/// Most bytes of output text streamed per commit (as sent, not as read); the rest is dropped (the retained
/// tail of a failed commit still has the end).
pub const MAX_STREAMED_OUTPUT_BYTES: usize = 1024 * 1024;

/// Turns the runner's chunks into events: whole characters only (a character
/// split between two reads is held until its end arrives), numbered in order,
/// and capped.
pub struct OutputRelay {
    cap: usize,
    sent: usize,
    seq: u64,
    capped: bool,
    /// An incomplete character at the end of each stream so far.
    pending: [Vec<u8>; 2],
}

impl Default for OutputRelay {
    fn default() -> Self {
        Self::new()
    }
}

impl OutputRelay {
    pub fn new() -> Self {
        Self::with_cap(MAX_STREAMED_OUTPUT_BYTES)
    }

    pub fn with_cap(cap: usize) -> Self {
        Self {
            cap,
            sent: 0,
            seq: 0,
            capped: false,
            pending: [Vec::new(), Vec::new()],
        }
    }

    /// The events one [`CommitEvent`] of the core stands for.
    pub fn event(&mut self, event: CommitEvent) -> Vec<CommitEventDto> {
        match event {
            CommitEvent::Output(chunk) => self.push(chunk),
            CommitEvent::WaitingForLock { attempt, max, path } => {
                vec![CommitEventDto::WaitingForLock {
                    attempt,
                    max,
                    path: path.to_string_lossy().into_owned(),
                }]
            }
        }
    }

    pub fn push(&mut self, chunk: OutputChunk) -> Vec<CommitEventDto> {
        if self.capped {
            return Vec::new();
        }
        let slot = Self::slot(chunk.stream);
        let mut bytes = std::mem::take(&mut self.pending[slot]);
        bytes.extend_from_slice(&chunk.bytes);
        let (text, rest) = split_text(&bytes);
        self.pending[slot] = rest;
        let mut events = Vec::new();
        self.output(&mut events, chunk.stream, text);
        events
    }

    /// The characters still held when the process ended, which will never be completed.
    pub fn finish(&mut self) -> Vec<CommitEventDto> {
        let mut events = Vec::new();
        for stream in [OutputStream::Stdout, OutputStream::Stderr] {
            let bytes = std::mem::take(&mut self.pending[Self::slot(stream)]);
            let text = String::from_utf8_lossy(&bytes).into_owned();
            self.output(&mut events, stream, text);
        }
        events
    }

    fn slot(stream: OutputStream) -> usize {
        match stream {
            OutputStream::Stdout => 0,
            OutputStream::Stderr => 1,
        }
    }

    /// Sends `text` as far as the cap allows. The cap counts the bytes of the text sent (a
    /// replacement character is 3), cut at a character boundary.
    fn output(&mut self, events: &mut Vec<CommitEventDto>, stream: OutputStream, mut text: String) {
        if self.capped || text.is_empty() {
            return;
        }
        let room = self.cap - self.sent;
        if text.len() > room {
            let mut end = room;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            self.capped = true;
            self.pending = [Vec::new(), Vec::new()];
        }
        self.sent += text.len();
        if !text.is_empty() {
            events.push(CommitEventDto::Output {
                seq: self.seq,
                stream: match stream {
                    OutputStream::Stdout => OutputStreamDto::Stdout,
                    OutputStream::Stderr => OutputStreamDto::Stderr,
                },
                text,
            });
            self.seq += 1;
        }
        if self.capped {
            events.push(CommitEventDto::OutputCapped {
                limit_bytes: self.cap,
            });
        }
    }
}

/// The text of `bytes` (invalid sequences become U+FFFD) and an incomplete
/// character at its end, if any.
fn split_text(bytes: &[u8]) -> (String, Vec<u8>) {
    let mut text = String::new();
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                text.push_str(valid);
                return (text, Vec::new());
            }
            Err(error) => {
                let (valid, after) = rest.split_at(error.valid_up_to());
                text.push_str(&String::from_utf8_lossy(valid));
                match error.error_len() {
                    Some(length) => {
                        text.push('\u{fffd}');
                        rest = &after[length..];
                    }
                    None => return (text, after.to_vec()),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

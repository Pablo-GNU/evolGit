//! Protocol 5 `worktree_stage` scopes and lock-wait progress.

use evolgit_core::{repository::StageEvent, StageDirection, StageScope};
use serde::{Deserialize, Serialize};

use crate::{dto::PathDto, error::IpcError, input::decode_file_path};

pub const STAGE_EVENT_METHOD: &str = "worktree_stage/event";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StageDirectionDto {
    Stage,
    Unstage,
}

impl From<StageDirectionDto> for StageDirection {
    fn from(direction: StageDirectionDto) -> Self {
        match direction {
            StageDirectionDto::Stage => Self::Stage,
            StageDirectionDto::Unstage => Self::Unstage,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StageScopeDto {
    All {},
    File {
        path_raw: String,
    },
    Hunk {
        path_raw: String,
        index: usize,
        review: String,
    },
}

impl StageScopeDto {
    pub fn to_scope(self) -> Result<StageScope, IpcError> {
        Ok(match self {
            Self::All {} => StageScope::All,
            Self::File { path_raw } => StageScope::File(decode_file_path(&path_raw)?),
            Self::Hunk {
                path_raw,
                index,
                review,
            } => StageScope::Hunk {
                path: decode_file_path(&path_raw)?,
                index,
                review,
            },
        })
    }
}

/// One attempt observed the owning worktree's `index.lock`.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StageLockDto {
    pub attempt: u32,
    pub max: u32,
    pub path: String,
}

/// A write-time collision has no retry counter. Keep protocol 5's wait
/// shape unchanged, including for agents built before this event was added.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "event", rename_all = "camelCase", deny_unknown_fields)]
pub enum StageEventDto {
    Changed {
        path: PathDto,
    },
    WriteLocked {
        path: String,
    },
    #[serde(untagged)]
    WaitingForLock(StageLockDto),
}

impl From<StageEvent<'_>> for StageEventDto {
    fn from(event: StageEvent<'_>) -> Self {
        match event {
            StageEvent::Changed { path } => Self::Changed {
                path: path.clone().into(),
            },
            StageEvent::WaitingForLock { attempt, path } => Self::WaitingForLock(StageLockDto {
                attempt: attempt.attempt,
                max: attempt.max,
                path: path.to_string_lossy().into_owned(),
            }),
            StageEvent::WriteLocked { path } => Self::WriteLocked {
                path: path.to_string_lossy().into_owned(),
            },
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageEventNotificationDto<E> {
    pub operation_id: String,
    #[serde(flatten)]
    pub event: E,
}

pub fn unknown_stage_snapshot() -> IpcError {
    IpcError::new(
        "stale_snapshot",
        "The selected changes were not reviewed in this session or have been replaced; review them again before staging or unstaging",
    )
}

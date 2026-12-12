//! Protocol 5 `worktree_stage` scopes and lock-wait progress.

use evolgit_core::{StageDirection, StageScope};
use serde::{Deserialize, Serialize};

use crate::{error::IpcError, input::decode_file_path};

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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageEventNotificationDto {
    pub operation_id: String,
    #[serde(flatten)]
    pub event: StageLockDto,
}

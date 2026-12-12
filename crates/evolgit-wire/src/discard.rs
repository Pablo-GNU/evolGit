//! Protocol 5 typed Discard preview, confirmation and observed outcomes.

use evolgit_core::{DiscardAction, DiscardPreview, DiscardRequest, DiscardResult, DiscardScope};
use serde::{Deserialize, Serialize};

use crate::{diff::DiffSideDto, dto::PathDto, error::IpcError, input::decode_file_path};

pub const DISCARD_EVENT_METHOD: &str = "worktree_discard/event";

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscardSelectionDto {
    pub scope: DiscardScopeDto,
    #[serde(default)]
    pub delete_new_files: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DiscardScopeDto {
    All {},
    File {
        path_raw: String,
    },
    Hunk {
        path_raw: String,
        side: DiffSideDto,
        index: usize,
        review: String,
    },
}

impl DiscardSelectionDto {
    pub fn to_request(self) -> Result<DiscardRequest, IpcError> {
        let scope = match self.scope {
            DiscardScopeDto::All {} => DiscardScope::All,
            DiscardScopeDto::File { path_raw } => DiscardScope::File(decode_file_path(&path_raw)?),
            DiscardScopeDto::Hunk {
                path_raw,
                side,
                index,
                review,
            } => DiscardScope::Hunk {
                path: decode_file_path(&path_raw)?,
                side: side.into(),
                index,
                review,
            },
        };
        Ok(DiscardRequest {
            scope,
            delete_new_files: self.delete_new_files,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DiscardActionDto {
    RestoreHead,
    DeleteStagedNew,
    DeleteUntracked,
    ReverseUnstagedHunk,
    ReverseStagedHunk,
}

impl From<DiscardAction> for DiscardActionDto {
    fn from(action: DiscardAction) -> Self {
        match action {
            DiscardAction::RestoreHead => Self::RestoreHead,
            DiscardAction::DeleteStagedNew => Self::DeleteStagedNew,
            DiscardAction::DeleteUntracked => Self::DeleteUntracked,
            DiscardAction::ReverseUnstagedHunk => Self::ReverseUnstagedHunk,
            DiscardAction::ReverseStagedHunk => Self::ReverseStagedHunk,
        }
    }
}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardStepDto {
    pub action: DiscardActionDto,
    /// For `restore`/`rm`, send raw NUL-terminated `paths` on stdin; for
    /// `clean`, append the literal paths to `args`. For hunks, send `patch` on stdin.
    pub args: Vec<String>,
    pub paths: Vec<PathDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardPreviewDto {
    pub worktree: PathDto,
    pub steps: Vec<DiscardStepDto>,
    pub excluded_new_files: Vec<PathDto>,
    pub recovery_unavailable_reason: String,
    pub review: String,
}

impl From<DiscardPreview> for DiscardPreviewDto {
    fn from(preview: DiscardPreview) -> Self {
        Self {
            worktree: preview.worktree.into(),
            steps: preview
                .steps
                .into_iter()
                .map(|step| DiscardStepDto {
                    action: step.action.into(),
                    args: step.action.args().iter().map(ToString::to_string).collect(),
                    paths: step.paths.into_iter().map(PathDto::from).collect(),
                    patch: step.patch,
                })
                .collect(),
            excluded_new_files: preview
                .excluded_new_files
                .into_iter()
                .map(PathDto::from)
                .collect(),
            recovery_unavailable_reason: preview.recovery_unavailable_reason.into(),
            review: preview.review,
        }
    }
}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardEffectDto {
    pub path: PathDto,
    /// `null` means the index effect could not be observed.
    pub index_changed: Option<bool>,
    /// `null` means the worktree effect could not be observed.
    pub worktree_changed: Option<bool>,
}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardFailureDto {
    pub action: DiscardActionDto,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardResultDto {
    pub effects: Vec<DiscardEffectDto>,
    /// Reviewed paths that were never passed to Git, in plan order.
    #[serde(default)]
    pub unattempted_paths: Vec<PathDto>,
    /// A failure during execution can coexist with observed effects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<DiscardFailureDto>,
}

impl From<DiscardResult> for DiscardResultDto {
    fn from(result: DiscardResult) -> Self {
        Self {
            effects: result
                .effects
                .into_iter()
                .map(|effect| DiscardEffectDto {
                    path: effect.path.into(),
                    index_changed: effect.index_changed,
                    worktree_changed: effect.worktree_changed,
                })
                .collect(),
            unattempted_paths: result
                .unattempted_paths
                .into_iter()
                .map(PathDto::from)
                .collect(),
            failure: result.failure.map(|failure| DiscardFailureDto {
                action: failure.action.into(),
                code: failure.error.code().to_owned(),
                message: failure.error.to_string(),
            }),
        }
    }
}

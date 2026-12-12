//! Wire contract for the on-demand read of one path and side of status.

use evolgit_core::{DiffContent, DiffSide, DiffUnavailable, PatchHunk, WorktreeDiff};
use serde::{Deserialize, Serialize};

use crate::dto::PathDto;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiffSideDto {
    Staged,
    Unstaged,
    Untracked,
}

impl From<DiffSideDto> for DiffSide {
    fn from(side: DiffSideDto) -> Self {
        match side {
            DiffSideDto::Staged => Self::Staged,
            DiffSideDto::Unstaged => Self::Unstaged,
            DiffSideDto::Untracked => Self::Untracked,
        }
    }
}

impl From<DiffSide> for DiffSideDto {
    fn from(side: DiffSide) -> Self {
        match side {
            DiffSide::Staged => Self::Staged,
            DiffSide::Unstaged => Self::Unstaged,
            DiffSide::Untracked => Self::Untracked,
        }
    }
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeDiffDto {
    pub side: DiffSideDto,
    pub path: PathDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_path: Option<PathDto>,
    pub content: DiffContentDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hunk_review: Option<String>,
}

impl From<WorktreeDiff> for WorktreeDiffDto {
    fn from(diff: WorktreeDiff) -> Self {
        Self {
            side: diff.side.into(),
            path: diff.path.into(),
            original_path: diff.original_path.map(PathDto::from),
            content: diff.content.into(),
            hunk_review: diff.hunk_review,
        }
    }
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DiffContentDto {
    Patch {
        header: String,
        hunks: Vec<PatchHunkDto>,
    },
    Untracked {
        text: String,
    },
    Unavailable {
        reason: DiffUnavailableDto,
    },
}

impl From<DiffContent> for DiffContentDto {
    fn from(content: DiffContent) -> Self {
        match content {
            DiffContent::Patch { header, hunks } => Self::Patch {
                header,
                hunks: hunks.into_iter().map(PatchHunkDto::from).collect(),
            },
            DiffContent::Untracked { text } => Self::Untracked { text },
            DiffContent::Unavailable { reason } => Self::Unavailable {
                reason: reason.into(),
            },
        }
    }
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchHunkDto {
    pub old_start: u64,
    pub old_lines: u64,
    pub new_start: u64,
    pub new_lines: u64,
    pub text: String,
}

impl From<PatchHunk> for PatchHunkDto {
    fn from(hunk: PatchHunk) -> Self {
        Self {
            old_start: hunk.old_start,
            old_lines: hunk.old_lines,
            new_start: hunk.new_start,
            new_lines: hunk.new_lines,
            text: hunk.text,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiffUnavailableDto {
    Binary,
    NonUtf8,
    TooLarge,
    NoPatch,
    Unsupported,
    Unreadable,
}

impl From<DiffUnavailable> for DiffUnavailableDto {
    fn from(reason: DiffUnavailable) -> Self {
        match reason {
            DiffUnavailable::Binary => Self::Binary,
            DiffUnavailable::NonUtf8 => Self::NonUtf8,
            DiffUnavailable::TooLarge => Self::TooLarge,
            DiffUnavailable::NoPatch => Self::NoPatch,
            DiffUnavailable::Unsupported => Self::Unsupported,
            DiffUnavailable::Unreadable => Self::Unreadable,
        }
    }
}

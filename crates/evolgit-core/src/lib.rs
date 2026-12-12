//! Repository inspection and guarded writes with native Git (including in the agent).

pub mod commit_context;
pub mod environment;
pub mod error;
pub mod location;
pub mod repository;
pub mod write_guard;
pub mod wsl;

pub use environment::Environment;
pub use error::CoreError;
pub use location::{
    classify_location, classify_location_on, parse_input_path, route_location, route_location_on,
    warnings, Host, InputPath, LocationKind, LocationWarning, Route,
};
pub use repository::{
    CommitEvent, CommitPreview, CommitReport, CommitResult, DiffContent, DiffSide, DiffUnavailable,
    DiscardAction, DiscardEffect, DiscardFailure, DiscardPreview, DiscardRequest, DiscardResult,
    DiscardScope, DiscardStep, LocationCheck, PatchHunk, Repository, RepositoryKind,
    RepositoryService, StageDirection, StageScope, WorktreeDiff, WorktreeEntry, WorktreeStatus,
    DISCARD_UNAVAILABLE_REASON,
};
pub use write_guard::{
    wait_for_index_lock, wait_for_index_lock_with, HeadChange, HeadSnapshot, LockAttempt, LockWait,
    SnapshotDrift, WriteSnapshot, INDEX_LOCK_BACKOFF,
};

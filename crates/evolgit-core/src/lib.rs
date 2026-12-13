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

#[cfg(test)]
#[test]
#[allow(clippy::unwrap_used)]
fn integration_test_files_are_registered() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let tests = root.join("tests");
    let registered: Vec<_> = include_str!("../Cargo.toml")
        .split("[[test]]")
        .skip(1)
        .filter_map(|target| {
            let field = |key| {
                target
                    .lines()
                    .map(str::trim)
                    .take_while(|line| !line.starts_with('['))
                    .filter_map(|line| line.split_once('='))
                    .find(|(name, _)| name.trim() == key)
                    .and_then(|(_, value)| value.trim().strip_prefix('"')?.strip_suffix('"'))
            };
            field("path")
                .map(|path| root.join(path))
                .or_else(|| field("name").map(|name| tests.join(format!("{name}.rs"))))
        })
        .collect();
    for entry in std::fs::read_dir(&tests).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }
        // Discard probes are registered as unit modules in repository.rs so
        // the engine's test-only switch never crosses a crate boundary.
        let file = path.file_name().and_then(|name| name.to_str()).unwrap();
        let unit_module = format!("#[cfg(test)]\n#[path = \"../tests/{file}\"]\nmod ");
        assert!(
            registered.contains(&path) || include_str!("repository.rs").contains(&unit_module),
            "missing [[test]] or unit test registration for tests/{file}"
        );
    }
}

use super::*;
use std::io;

fn old_git() -> GitVersion {
    GitVersion {
        major: 2,
        minor: 35,
        patch: 0,
        raw: "git version 2.35.0".into(),
    }
}

#[test]
fn pins_every_ipc_code() {
    for (error, code) in [
        (
            CoreError::InvalidPath {
                reason: "fixture".into(),
            },
            "invalid_path",
        ),
        (
            CoreError::GitMissing {
                program: "git".into(),
            },
            "git_missing",
        ),
        (
            CoreError::GitTooOld {
                found: old_git(),
                required: (2, 36, 0),
            },
            "git_too_old",
        ),
        (CoreError::NotARepository, "not_a_repository"),
        (
            CoreError::LinuxPathOnWindows {
                path: "/home/u/repo".into(),
            },
            "linux_path_on_windows",
        ),
        (CoreError::DubiousOwnership, "dubious_ownership"),
        (CoreError::PathOutsideRepository, "path_outside_repository"),
        (
            CoreError::BareRepositoryHasNoWorkTree,
            "bare_repository_has_no_work_tree",
        ),
        (
            CoreError::WorktreeMissing {
                path: GitPath::from("/missing"),
            },
            "worktree_missing",
        ),
        (
            CoreError::GitFailed {
                code: Some(128),
                stderr: "fatal".into(),
            },
            "git_failed",
        ),
        (
            CoreError::Timeout {
                after: Duration::from_secs(1),
            },
            "timeout",
        ),
        (CoreError::OutputTooLarge { limit: 128 }, "output_too_large"),
        (
            CoreError::IdentityUnset {
                missing_name: true,
                missing_email: false,
            },
            "identity_unset",
        ),
        (
            CoreError::InvalidCommitPlan(evolgit_git::PlanError::EmptyMessage),
            "invalid_commit_plan",
        ),
        (
            CoreError::StaleSnapshot {
                drift: Box::new(crate::write_guard::SnapshotDrift {
                    head: None,
                    staged_added: vec![],
                    staged_removed: vec![],
                    staged_changed: vec![GitPath::from("a.txt")],
                }),
            },
            "stale_snapshot",
        ),
        (
            CoreError::IndexLocked {
                lock_path: "/repo/.git/index.lock".into(),
            },
            "index_locked",
        ),
        (
            CoreError::ParseWorktrees(WorktreeParseError::MissingPath { record: 0 }),
            "parse_error",
        ),
        (
            CoreError::ParseStatus(StatusParseError::TruncatedRename { index: 0 }),
            "parse_error",
        ),
    ] {
        assert_eq!(error.code(), code, "{error:?}");
        let report: &dyn std::error::Error = &error;
        assert!(!report.to_string().is_empty());
    }
}

#[test]
fn maps_runner_errors_without_losing_diagnostics() {
    let after = Duration::from_secs(2);
    for (original, expected) in [
        (
            GitError::GitNotFound {
                program: "missing-git".into(),
            },
            CoreError::GitMissing {
                program: "missing-git".into(),
            },
        ),
        (
            GitError::NotExecutable {
                program: "bad-git".into(),
            },
            CoreError::GitMissing {
                program: "bad-git".into(),
            },
        ),
        (
            GitError::GitTooOld {
                found: old_git(),
                required: (2, 36, 0),
            },
            CoreError::GitTooOld {
                found: old_git(),
                required: (2, 36, 0),
            },
        ),
        (GitError::Timeout { after }, CoreError::Timeout { after }),
        (
            GitError::OutputTooLarge { limit: 42 },
            CoreError::OutputTooLarge { limit: 42 },
        ),
        (
            GitError::NotARepository {
                dir: "/not-repo".into(),
            },
            CoreError::NotARepository,
        ),
        (
            GitError::DubiousOwnership {
                dir: "/unsafe".into(),
            },
            CoreError::DubiousOwnership,
        ),
        (
            GitError::CommandFailed {
                code: Some(3),
                stderr: "details".into(),
            },
            CoreError::GitFailed {
                code: Some(3),
                stderr: "details".into(),
            },
        ),
    ] {
        assert_eq!(CoreError::from(original), expected);
    }
    for (original, detail) in [
        (
            GitError::UnparsableVersion {
                raw: "mystery version".into(),
            },
            "mystery version",
        ),
        (
            GitError::Io {
                kind: io::ErrorKind::Other,
                message: "I/O details".into(),
            },
            "I/O details",
        ),
    ] {
        assert!(
            matches!(CoreError::from(original), CoreError::GitFailed { code: None, stderr }
            if stderr.contains(detail))
        );
    }
}

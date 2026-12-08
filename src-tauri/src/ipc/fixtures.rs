#![allow(clippy::unwrap_used)]

use std::{env, fs, path::Path, time::Duration};

use evolgit_core::{
    CoreError, LocationKind, LocationWarning, Repository, RepositoryKind, WorktreeEntry,
    WorktreeStatus,
};
use evolgit_git::{
    path::GitPath,
    status::{
        AheadBehind, BranchHead, BranchInfo, ChangeKind, Conflict, ConflictKind, FileChange,
        StatusGroups,
    },
    worktree::{Lock, Prunable, Worktree, WorktreeKind, WorktreeParseError},
    GitCapabilities, GitVersion,
};
use serde::Serialize;

use super::{
    dto::{BranchDto, BranchHeadDto, RepositoryDto, WarningDto, WorktreeDto, WorktreeStatusDto},
    error::IpcError,
    handlers::{close_repository, AppState},
};

fn assert_fixture(name: &str, value: impl Serialize) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ipc")
        .join(name);
    let actual = serde_json::to_value(value).unwrap();
    // Refresh intentionally from the Rust wire contract; normal runs only read and compare.
    if env::var("UPDATE_FIXTURES").as_deref() == Ok("1") {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            format!("{}\n", serde_json::to_string_pretty(&actual).unwrap()),
        )
        .unwrap();
    }
    let contents = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("Reading {}: {error}", path.display()));
    let expected: serde_json::Value = serde_json::from_str(&contents).unwrap();
    assert_eq!(actual, expected, "{}", path.display());
}

fn git_version() -> GitVersion {
    GitVersion {
        major: 2,
        minor: 53,
        patch: 0,
        raw: "git version 2.53.0".into(),
    }
}

fn path(bytes: &[u8]) -> GitPath {
    GitPath::from(bytes.to_vec())
}

#[test]
fn repository_fixtures() {
    let main = Repository {
        root: path(b"/repo/main"),
        common_dir: path(b"/repo/main/.git"),
        kind: RepositoryKind::Normal,
        is_linked_worktree: false,
        location: LocationKind::Native,
        warnings: vec![],
        git: GitCapabilities {
            version: git_version(),
            supports_path_format_absolute: true,
            supports_worktree_list_z: true,
        },
    };
    let linked = Repository {
        root: path(b"//wsl.localhost/Debian/repo/topic"),
        common_dir: path(b"//wsl.localhost/Debian/repo/main/.git"),
        is_linked_worktree: true,
        location: LocationKind::WslUnc {
            distro: "Debian".into(),
        },
        warnings: vec![LocationWarning::WslUncPath {
            distro: "Debian".into(),
        }],
        ..main.clone()
    };
    assert_fixture(
        "repository-main.json",
        RepositoryDto::from_repository("r1".into(), main),
    );
    assert_fixture(
        "repository-linked.json",
        RepositoryDto::from_repository("r2".into(), linked),
    );
}

fn entry(bytes: &[u8], branch: Option<&str>, kind: WorktreeKind) -> WorktreeEntry {
    WorktreeEntry {
        worktree: Worktree {
            path: path(bytes),
            head: (kind != WorktreeKind::Bare)
                .then(|| "0123456789abcdef0123456789abcdef01234567".into()),
            branch: branch.map(str::to_owned),
            kind,
            detached: branch.is_none() && kind != WorktreeKind::Bare,
            locked: None,
            prunable: None,
            unknown_attributes: vec![],
        },
        exists_on_disk: true,
        is_selected_root: kind == WorktreeKind::Main,
    }
}

fn linked_entry() -> WorktreeEntry {
    entry(
        b"/repo/topic",
        Some("refs/heads/topic"),
        WorktreeKind::Linked,
    )
}

#[test]
fn worktree_fixture() {
    let mut locked = entry(
        b"/repo/locked",
        Some("refs/heads/locked"),
        WorktreeKind::Linked,
    );
    locked.worktree.locked = Some(Lock {
        reason: Some("portable drive".into()),
    });
    let mut missing = entry(
        b"/repo/missing",
        Some("refs/heads/missing"),
        WorktreeKind::Linked,
    );
    missing.worktree.prunable = Some(Prunable { reason: None });
    missing.exists_on_disk = false;
    let entries = [
        entry(b"/repo/main", Some("refs/heads/main"), WorktreeKind::Main),
        linked_entry(),
        entry(b"/repo/detached", None, WorktreeKind::Linked),
        locked,
        missing,
        entry(b"/repo/non-utf8-\xff", None, WorktreeKind::Linked),
        entry(b"/repo/bare", None, WorktreeKind::Bare),
    ]
    .map(WorktreeDto::from);
    assert_fixture("worktrees.json", entries);
}

#[test]
fn status_fixture() {
    let entry = linked_entry();
    let status = WorktreeStatus {
        branch: BranchInfo {
            oid: entry.worktree.head.clone(),
            head: BranchHead::Named("topic".into()),
            upstream: Some("origin/topic".into()),
            ahead_behind: Some(AheadBehind {
                ahead: 1,
                behind: 2,
            }),
        },
        groups: StatusGroups {
            staged: vec![FileChange {
                path: path(b"renamed file.txt"),
                kind: ChangeKind::Renamed,
                original_path: Some(path(b"rename me.txt")),
            }],
            unstaged: vec![FileChange {
                path: path(b"renamed file.txt"),
                kind: ChangeKind::Modified,
                original_path: None,
            }],
            untracked: vec![path(b"new file.txt")],
            conflicted: vec![Conflict {
                path: path(b"tracked.txt"),
                kind: ConflictKind::BothModified,
            }],
        },
        unknown_headers: vec![],
        entry,
    };
    assert_fixture("status.json", WorktreeStatusDto::from(status));
}

#[test]
fn error_fixture() {
    let core_errors = [
        CoreError::InvalidPath {
            reason: "relative path".into(),
        },
        CoreError::GitMissing {
            program: "git".into(),
        },
        CoreError::GitTooOld {
            found: git_version(),
            required: (3, 0, 0),
        },
        CoreError::NotARepository,
        CoreError::DubiousOwnership,
        CoreError::PathOutsideRepository,
        CoreError::BareRepositoryHasNoWorkTree,
        CoreError::WorktreeMissing {
            path: path(b"/repo/missing"),
        },
        CoreError::GitFailed {
            code: Some(1),
            stderr: "Git failure".into(),
        },
        CoreError::Timeout {
            after: Duration::from_secs(5),
        },
        CoreError::OutputTooLarge { limit: 1024 },
        CoreError::ParseWorktrees(WorktreeParseError::MissingPath { record: 0 }),
    ];
    let mut errors: Vec<_> = core_errors.into_iter().map(IpcError::from).collect();
    errors.push(close_repository(&AppState::default(), "r1".into()).unwrap_err());
    errors.push(IpcError::new(
        "internal_error",
        "Repository state is unavailable",
    ));
    errors.extend([
        IpcError::wsl_unavailable("WSL launcher was not found: wsl.exe"),
        IpcError::distro_not_found("There is no distribution with the supplied name."),
        IpcError::agent_not_installed(
            "The EvolGit agent is not installed: No such file or directory",
        ),
        IpcError::agent_failed("The EvolGit agent did not answer within 30s"),
        IpcError::protocol_mismatch(
            "The EvolGit agent speaks protocol version 2; this app needs version 1",
        ),
        IpcError::from(CoreError::LinuxPathOnWindows {
            path: "/home/u/repo".into(),
        }),
    ]);
    assert_fixture("errors.json", errors);
}

#[test]
fn branch_without_upstream_and_mount_warning_wire_shapes() {
    assert_eq!(
        serde_json::to_value(BranchDto {
            oid: None,
            head: BranchHeadDto::Unknown,
            upstream: None,
            ahead_behind: None,
        })
        .unwrap(),
        serde_json::json!({ "head": { "kind": "unknown" } })
    );
    assert_eq!(
        serde_json::to_value(WarningDto::SlowWindowsMount).unwrap(),
        serde_json::json!({ "code": "slow_windows_mount" })
    );
}

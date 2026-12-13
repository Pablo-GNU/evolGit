#![allow(clippy::unwrap_used)]

use std::{env, fs, path::Path, time::Duration};

use evolgit_core::{
    commit_context::{CommitContext, IdentityUnset, StagedCounts, StagedSummary},
    CommitEvent, CommitPreview, CommitReport, CommitResult, CoreError, HeadChange, HeadSnapshot,
    LocationKind, LocationWarning, Repository, RepositoryKind, SnapshotDrift, WorktreeEntry,
    WorktreeStatus, WriteSnapshot,
};
use evolgit_git::{
    path::GitPath,
    runner::{GpgFormat, SigningConfig, TipCommit},
    status::{
        AheadBehind, BranchHead, BranchInfo, ChangeKind, Conflict, ConflictKind, FileChange,
        StatusGroups, StatusReport,
    },
    worktree::{Lock, Prunable, Worktree, WorktreeKind, WorktreeParseError},
    Acceptance, CloneError, CloneFailure, CloneOutcome, ClonePlanError, CloneStatus,
    DestinationAfter, GitCapabilities, GitVersion, HostKeyReport, HostKeyState, PhaseUpdate,
    PlanError, RetainedOutput, SshError, SshKey,
};
use evolgit_wire::clone::failure_code;
use serde::Serialize;

use super::{
    dto::{
        AcceptHostKeyDto, AgentStatusDto, BranchDto, BranchHeadDto, CloneEventDto, CloneEventRelay,
        CloneFinalDto, ClonePhaseDto, ClonePlanDto, CloneStartedDto, CommitContextDto,
        CommitEventDto, CommitFinalDto, CommitModeDto, CommitPlanDto, CommitPreviewDto,
        CommitStartedDto, EnableEnvironmentDto, EnvironmentDto, EnvironmentEntryDto,
        EnvironmentKindDto, EnvironmentStateDto, GitDto, HostKeyReportDto, InstallAgentDto,
        LocationCheckDto, OpenOutcomeDto, OpenRepositoryDto, OutputRelay, OutputStreamDto, PathDto,
        RecentRepositoryDto, RepositoryDto, SigningDto, WarningDto, WorktreeDto, WorktreeStatusDto,
        WslProblemDto,
    },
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

/// A repository at `root`, as the clone's own open reports it.
fn repository_on(root: &str) -> Repository {
    Repository {
        root: GitPath::from(root),
        common_dir: GitPath::from(format!("{root}/.git").as_str()),
        kind: RepositoryKind::Normal,
        is_linked_worktree: false,
        location: LocationKind::Native,
        warnings: vec![],
        git: GitCapabilities {
            version: git_version(),
            supports_path_format_absolute: true,
            supports_worktree_list_z: true,
        },
    }
}

#[test]
fn worktree_action_fixtures() {
    use super::worktree::{WorktreeDiffRequest, WorktreeStageRequest};
    use evolgit_wire::{
        diff::WorktreeDiffDto,
        input::decode_file_path,
        stage::{unknown_stage_snapshot, StageEventDto, StageLockDto},
    };
    use serde_json::{from_value, json, Value};

    let fixture: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/ipc/worktree-actions.json"
    ))
    .unwrap();
    let diff_requests: Vec<WorktreeDiffRequest> =
        from_value(fixture["diffRequests"].clone()).unwrap();
    let stage_requests: Vec<WorktreeStageRequest> =
        from_value(fixture["stageRequests"].clone()).unwrap();
    let diffs: Vec<WorktreeDiffDto> = from_value(fixture["diffs"].clone()).unwrap();
    let rename = WorktreeDiffDto::from(evolgit_core::WorktreeDiff {
        side: evolgit_core::DiffSide::Staged,
        path: path(b"c"),
        original_path: Some(path(b"a")),
        content: evolgit_core::DiffContent::Unavailable {
            reason: evolgit_core::DiffUnavailable::Binary,
        },
        hunk_review: None,
    });
    assert_eq!(diffs[2], rename);
    let path = "/repo/.git/index.lock";
    assert_fixture(
        "worktree-actions.json",
        json!({
            "diffRequests": diff_requests,
            "diffs": diffs,
            "stageRequests": stage_requests,
            "events": [
                StageEventDto::WaitingForLock(StageLockDto { attempt: 1, max: 5, path: path.into() }),
                StageEventDto::WriteLocked { path: path.into() },
                StageEventDto::Changed { path: diffs[0].path.clone() },
            ],
            "refusals": [
                IpcError::from(CoreError::IndexLocked { lock_path: path.into() }),
                unknown_stage_snapshot(),
                IpcError::from(CoreError::WriteBusy),
                decode_file_path("bad!").unwrap_err(),
            ],
        }),
    );
    let mut invalid = fixture["stageRequests"][2].clone();
    invalid["scope"]["patch"] = json!("caller-supplied patch");
    assert!(from_value::<WorktreeStageRequest>(invalid).is_err());
    let mut invalid_event = fixture["events"][1].clone();
    invalid_event["attempt"] = json!(2);
    assert!(from_value::<StageEventDto>(invalid_event).is_err());
}

#[test]
fn worktree_discard_fixture() {
    use super::worktree::{WorktreeDiscardPreviewRequest, WorktreeDiscardRequest};
    use evolgit_core::{
        DiscardAction, DiscardEffect, DiscardFailure, DiscardPreview, DiscardResult, DiscardStep,
        DISCARD_UNAVAILABLE_REASON,
    };
    use evolgit_wire::{
        discard::{DiscardPreviewDto, DiscardResultDto},
        input::decode_file_path,
        stage::StageLockDto,
    };
    use serde_json::{from_value, json, Value};

    let fixture: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/ipc/worktree-discard.json"
    ))
    .unwrap();
    let preview_request: WorktreeDiscardPreviewRequest =
        from_value(fixture["previewRequest"].clone()).unwrap();
    let confirm_request: WorktreeDiscardRequest =
        from_value(fixture["confirmRequest"].clone()).unwrap();
    let lock = "/repo/.git/index.lock";
    assert_fixture(
        "worktree-discard.json",
        json!({
            "previewRequest": preview_request,
            "confirmRequest": confirm_request,
            "preview": DiscardPreviewDto::from(DiscardPreview {
                worktree: path(b"/repo"),
                steps: vec![DiscardStep {
                    action: DiscardAction::RestoreHead,
                    paths: vec![path(b"a")],
                    patch: None,
                }],
                excluded_new_files: vec![path(b"b")],
                recovery_unavailable_reason: DISCARD_UNAVAILABLE_REASON,
                review: "discard-review".into(),
            }),
            "hunkPreview": DiscardPreviewDto::from(DiscardPreview {
                worktree: path(b"/repo"),
                steps: vec![DiscardStep {
                    action: DiscardAction::ReverseUnstagedHunk,
                    paths: vec![path(b"tracked.txt")],
                    patch: Some(concat!(
                        "diff --git a/tracked.txt b/tracked.txt\n",
                        "index df967b96a579e45a18b8251732d16804b2e56a55..6e5aa7ceca195942768e6e0997c3a0271b07fffc 100644\n",
                        "--- a/tracked.txt\n+++ b/tracked.txt\n@@ -1 +1 @@\n-base\n+dirty\n"
                    ).into()),
                }],
                excluded_new_files: vec![],
                recovery_unavailable_reason: DISCARD_UNAVAILABLE_REASON,
                review: "hunk-discard-review".into(),
            }),
            "success": DiscardResultDto::from(DiscardResult {
                effects: vec![DiscardEffect {
                    path: path(b"tracked.txt"),
                    index_changed: Some(false),
                    worktree_changed: Some(true),
                }],
                ..DiscardResult::default()
            }),
            "events": [StageLockDto { attempt: 1, max: 5, path: lock.into() }],
            "refusals": [
                IpcError::from(CoreError::DiscardUnavailable),
                IpcError::from(CoreError::StaleDiscardReview),
                decode_file_path("bad!").unwrap_err(),
                IpcError::from(CoreError::IndexLocked { lock_path: lock.into() }),
                IpcError::from(CoreError::WriteBusy),
                IpcError::from(CoreError::DiscardMissingCapability),
            ],
            "partial": DiscardResultDto::from(DiscardResult {
                effects: vec![DiscardEffect {
                    path: path(b"a"),
                    index_changed: None,
                    worktree_changed: Some(true),
                }],
                unattempted_paths: vec![path(b"b"), path(b"c")],
                failure: Some(DiscardFailure {
                    action: DiscardAction::DeleteStagedNew,
                    error: CoreError::IndexLocked { lock_path: lock.into() },
                }),
            }),
        }),
    );
    let mut invalid = fixture["confirmRequest"].clone();
    invalid["patch"] = json!("caller-supplied patch");
    assert!(from_value::<WorktreeDiscardRequest>(invalid).is_err());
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
    // Served by the agent of Debian: what the agent reports as native, the
    // desktop names `wsl`.
    let served = Repository {
        root: path(b"/home/u/repo/main"),
        common_dir: path(b"/home/u/repo/main/.git"),
        ..main.clone()
    };
    let mut wsl = RepositoryDto::from_repository("r3".into(), served);
    wsl.environment = EnvironmentDto::Wsl {
        distro: "Debian".into(),
    };
    assert_fixture("repository-wsl.json", wsl);
    assert_fixture(
        "repository-main.json",
        RepositoryDto::from_repository("r1".into(), main.clone()),
    );
    assert_fixture(
        "repository-linked.json",
        RepositoryDto::from_repository("r2".into(), linked),
    );
    // The answer of open_repository: the tab it registered, and the same tab when the
    // repository was already open and this call registered nothing (`D2`).
    let tab = RepositoryDto::from_repository("r1".into(), main.clone());
    assert_fixture(
        "open-repository.json",
        [
            OpenRepositoryDto {
                outcome: OpenOutcomeDto::Opened,
                repository: tab.clone(),
            },
            OpenRepositoryDto {
                outcome: OpenOutcomeDto::AlreadyOpen,
                repository: tab,
            },
        ],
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
            "The EvolGit agent speaks protocol version 4; this app needs version 5",
        ),
        IpcError::from(CoreError::LinuxPathOnWindows {
            path: "/home/u/repo".into(),
        }),
        IpcError::tool_owned_distribution(
            "docker-desktop is managed by Docker Desktop and cannot be used with EvolGit",
        ),
        IpcError::wsl_list_failed("wsl.exe --list --verbose: failed: the service is not running"),
        IpcError::response_too_large(
            "The response is larger than the 33554432 byte limit of one line",
        ),
    ]);
    // The commit editor's codes.
    errors.extend([
        IpcError::from(CoreError::IdentityUnset {
            missing_name: true,
            missing_email: true,
        }),
        IpcError::from(CoreError::InvalidCommitPlan(PlanError::EmptyMessage)),
        IpcError::from(CoreError::StaleSnapshot {
            drift: Box::new(SnapshotDrift {
                head: None,
                staged_added: vec![path(b"new.txt")],
                staged_removed: vec![],
                staged_changed: vec![],
            }),
        }),
        IpcError::from(CoreError::IndexLocked {
            lock_path: "/repo/.git/index.lock".into(),
        }),
        IpcError::commit_busy(),
        IpcError::wsl_commit_unavailable(),
        IpcError::unknown_operation(),
    ]);
    errors.extend([
        IpcError::from(CoreError::StageUnreadable {
            path: path(b"locked.txt"),
        }),
        IpcError::from(CoreError::WriteBusy),
        IpcError::from(CoreError::IndexRefreshFailed(Box::new(
            CoreError::PathOutsideRepository,
        ))),
        IpcError::from(CoreError::DiscardUnavailable),
        IpcError::from(CoreError::DiscardMissingCapability),
    ]);
    // The clone and its host key. The codes a failed clone carries are pinned with the
    // sentence the dialog shows above Git's own output; the rest are what the core and
    // the refusal paths answer with.
    errors.extend([
        IpcError::from(CloneError::Plan(ClonePlanError::EmptySource)),
        IpcError::clone_busy(),
        IpcError::clone_in_distribution_unavailable(),
        IpcError::new(
            failure_code(CloneFailure::Authentication),
            "Git could not authenticate to the source. Nothing was cloned.",
        ),
        IpcError::new(
            failure_code(CloneFailure::Network),
            "The source could not be reached. Nothing was cloned.",
        ),
        IpcError::new(
            failure_code(CloneFailure::NotFound),
            "The source has no such repository. Nothing was cloned.",
        ),
        IpcError::from(CloneError::Plan(ClonePlanError::DestinationExists {
            path: "/home/user/dev/parser".into(),
        })),
        IpcError::from(CloneError::Destination {
            path: "/home/user/dev/parser".into(),
            kind: std::io::ErrorKind::PermissionDenied,
            message: "Permission denied".into(),
        }),
        IpcError::new(
            "clone_cancelled",
            "The clone was stopped and the destination was left as it was.",
        ),
        IpcError::new(
            failure_code(CloneFailure::HostKey),
            "Git does not trust this host's key. Nothing was cloned.",
        ),
        IpcError::from(SshError::ChangedKey {
            host: "git.example.invalid".into(),
            port: 2222,
            key_type: "ssh-ed25519".into(),
        }),
        IpcError::from(SshError::ToolMissing {
            tool: "ssh-keyscan".into(),
        }),
        IpcError::from(SshError::ExternalTrustRequired),
        IpcError::from(SshError::GitSshConfigUnreadable),
        IpcError::from(SshError::ReviewStale),
        IpcError::from(SshError::FingerprintMismatch {
            accepted: "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n".into(),
            presented: vec!["SHA256:9zY8xW7vU6tS5rQ4pO3nM2lK1jI0hG9fE8dC7bA6zY5x".into()],
        }),
        IpcError::from(SshError::KnownHostsWrite {
            path: "/home/user/.ssh/known_hosts".into(),
            kind: std::io::ErrorKind::PermissionDenied,
            message: "Permission denied".into(),
        }),
    ]);
    assert_fixture("errors.json", errors);
}

fn wsl_entry(
    name: &str,
    state: EnvironmentStateDto,
    version: u8,
    is_default: bool,
    enabled: bool,
    agent: AgentStatusDto,
) -> EnvironmentEntryDto {
    EnvironmentEntryDto {
        name: name.into(),
        kind: EnvironmentKindDto::Wsl,
        state,
        wsl_version: Some(version),
        is_default,
        enabled,
        agent: Some(agent),
        tool_owned: false,
        owner: None,
        git: None,
        agent_version: None,
        agent_update_available: None,
        hidden_tool_owned: None,
        wsl_problem: None,
    }
}

/// A ready agent: its Git comes from `hello`, its version is the bundled one.
fn with_agent(
    entry: EnvironmentEntryDto,
    agent_version: &str,
    update_available: bool,
    git: Option<&str>,
) -> EnvironmentEntryDto {
    EnvironmentEntryDto {
        git: git.map(|version| GitDto {
            version: version.into(),
            supports_path_format_absolute: true,
            supports_worktree_list_z: true,
        }),
        agent_version: Some(agent_version.into()),
        agent_update_available: Some(update_available),
        ..entry
    }
}

fn debian() -> EnvironmentEntryDto {
    with_agent(
        wsl_entry(
            "Debian",
            EnvironmentStateDto::Running,
            2,
            true,
            true,
            AgentStatusDto::Ready,
        ),
        "0.0.0",
        false,
        Some("git version 2.47.3"),
    )
}

#[test]
fn environment_fixtures() {
    use AgentStatusDto::{Failed, InstallNeeded, NotChecked, NotEnabled, Ready, Starting};
    use EnvironmentStateDto::{Other, Running, Stopped};
    let host = EnvironmentEntryDto {
        name: "Windows".into(),
        kind: EnvironmentKindDto::Native,
        state: Running,
        wsl_version: None,
        is_default: false,
        enabled: true,
        agent: None,
        tool_owned: false,
        owner: None,
        git: None,
        agent_version: None,
        agent_update_available: None,
        hidden_tool_owned: Some(1),
        wsl_problem: None,
    };
    let environments = vec![
        host.clone(),
        debian(),
        wsl_entry("Ubuntu-24.04", Stopped, 2, false, false, NotEnabled),
        wsl_entry("kali-linux", Stopped, 1, false, true, InstallNeeded),
        wsl_entry("Alpine", Running, 2, false, false, Starting),
        wsl_entry(
            "Arch",
            Other,
            2,
            false,
            true,
            Failed {
                code: "agent_failed".into(),
                message: "The EvolGit agent did not answer within 30s".into(),
            },
        ),
    ];
    assert_fixture("environments.json", environments);
    // The answer when tool-owned distributions are asked for.
    assert_fixture(
        "environments-tool-owned.json",
        vec![
            EnvironmentEntryDto {
                hidden_tool_owned: Some(0),
                ..host.clone()
            },
            debian(),
            // Disabled, but this app installed its agent there.
            with_agent(
                wsl_entry("Ubuntu-24.04", Stopped, 2, false, false, NotEnabled),
                "0.0.0",
                false,
                None,
            ),
            // Ready with an agent older than the bundled one.
            with_agent(
                wsl_entry("Alpine", Running, 2, false, true, Ready),
                "0.0.0-older",
                true,
                Some("git version 2.43.0"),
            ),
            EnvironmentEntryDto {
                tool_owned: true,
                owner: Some("Docker Desktop".into()),
                ..wsl_entry("docker-desktop", Running, 2, false, false, NotEnabled)
            },
        ],
    );
    // What the read-only check reports for distributions that are not enabled.
    assert_fixture(
        "environments-checked.json",
        vec![
            EnvironmentEntryDto {
                hidden_tool_owned: Some(0),
                ..host.clone()
            },
            // Running, checked, nothing installed: not enabled and no version.
            wsl_entry("Debian", Running, 2, true, false, NotEnabled),
            // Running, checked, an older agent installed.
            with_agent(
                wsl_entry("Ubuntu-24.04", Running, 2, false, false, NotEnabled),
                "0.0.0-older",
                true,
                None,
            ),
            // Stopped: not checked, because checking would start it.
            wsl_entry("Gentoo", Stopped, 2, false, false, NotChecked),
        ],
    );
    // WSL could not be listed: the host is still listed, with the reason on its entry.
    assert_fixture(
        "environments-wsl-problem.json",
        vec![
            EnvironmentEntryDto {
                hidden_tool_owned: Some(0),
                wsl_problem: Some(WslProblemDto {
                    code: "wsl_list_failed".into(),
                    message: "wsl.exe --list --verbose: failed: Catastrophic failure\nError code: Wsl/Service/E_UNEXPECTED".into(),
                }),
                ..host.clone()
            },
            // Enabled earlier, so still listed (and still able to be turned off).
            EnvironmentEntryDto {
                wsl_version: None,
                ..wsl_entry("Debian", Other, 2, false, true, Ready)
            },
        ],
    );
    assert_fixture(
        "environments-wsl-unavailable.json",
        vec![EnvironmentEntryDto {
            hidden_tool_owned: Some(0),
            wsl_problem: Some(WslProblemDto {
                code: "wsl_unavailable".into(),
                message: "WSL launcher was not found: wsl.exe".into(),
            }),
            ..host
        }],
    );
    // Installing the agent enables nothing: the environment stays not enabled.
    assert_fixture(
        "install-agent.json",
        [
            InstallAgentDto::Plan {
                distro: "Ubuntu-24.04".into(),
                will_start: true,
                agent_version: "0.0.0".into(),
                agent_path: "~/.local/share/evolgit/agent/0.0.0/evolgit-agent".into(),
                confirmation: "8d2b6f41c07e93a5b1d4e6f208c5a739".into(),
            },
            InstallAgentDto::Installed {
                environment: EnvironmentEntryDto {
                    state: Running,
                    ..with_agent(
                        wsl_entry("Ubuntu-24.04", Stopped, 2, false, false, NotEnabled),
                        "0.0.0",
                        false,
                        None,
                    )
                },
            },
        ],
    );
    assert_fixture(
        "enable-environment.json",
        [
            EnableEnvironmentDto::Plan {
                distro: "Ubuntu-24.04".into(),
                will_start: true,
                agent_version: "0.0.0".into(),
                agent_path: "~/.local/share/evolgit/agent/0.0.0/evolgit-agent".into(),
                confirmation: "3f9c1e7a52b84d06a1e5c7d2b9f40836".into(),
            },
            EnableEnvironmentDto::Enabled {
                environment: debian(),
            },
        ],
    );
}

fn clone_plan(parent: &str, folder: &str, url: &str) -> ClonePlanDto {
    ClonePlanDto {
        parent: parent.into(),
        folder: folder.into(),
        url: url.into(),
    }
}

fn host_key_report(state: HostKeyState) -> HostKeyReport {
    let key = |key_type: &str, fingerprint: &str| SshKey {
        key_type: key_type.into(),
        fingerprint_sha256: fingerprint.into(),
        public_key: format!("{key_type} AAAAC3NzaC1lZDI1NTE5AAAAI{key_type}"),
    };
    HostKeyReport {
        host: "git.example.invalid".into(),
        port: 2222,
        user: Some("git".into()),
        state,
        keys: vec![
            key(
                "ssh-ed25519",
                "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n",
            ),
            key(
                "ssh-rsa",
                "SHA256:9zY8xW7vU6tS5rQ4pO3nM2lK1jI0hG9fE8dC7bA6zY5x",
            ),
        ],
        user_known_hosts: Some("/home/user/.ssh/known_hosts".into()),
    }
}

fn cloned_repository() -> RepositoryDto {
    RepositoryDto::from_repository("r4".into(), repository_on("/home/user/dev/parser"))
}

#[test]
fn clone_plan_and_started_fixtures() {
    assert_fixture(
        "clone-plan.json",
        [
            clone_plan(
                "/home/user/dev",
                "parser",
                "https://git.example.invalid/owner/parser.git",
            ),
            clone_plan(
                r"C:\dev",
                "parser",
                "git@git.example.invalid:owner/parser.git",
            ),
        ],
    );
    assert_fixture(
        "clone-started.json",
        CloneStartedDto {
            operation_id: "op1".into(),
        },
    );
}

/// Every event of a running clone: the capped output, the phases and the one
/// terminal event.
#[test]
fn clone_event_fixture() {
    let mut relay = CloneEventRelay::with_cap(72);
    let chunk = |stream, text: &str| {
        evolgit_git::CloneEvent::Output(evolgit_git::OutputChunk {
            stream,
            bytes: text.as_bytes().to_vec(),
        })
    };
    let mut events = relay.event(chunk(
        evolgit_git::OutputStream::Stdout,
        "Cloning into 'parser'...\n",
    ));
    for update in [
        PhaseUpdate {
            phase: evolgit_git::ClonePhase::Counting,
            percent: 100,
            items: Some((120, 120)),
        },
        PhaseUpdate {
            phase: evolgit_git::ClonePhase::Receiving,
            percent: 42,
            items: Some((42, 100)),
        },
        PhaseUpdate {
            phase: evolgit_git::ClonePhase::ResolvingDeltas,
            percent: 0,
            items: None,
        },
        PhaseUpdate {
            phase: evolgit_git::ClonePhase::UpdatingFiles,
            percent: 100,
            items: Some((9, 9)),
        },
    ] {
        events.extend(relay.event(evolgit_git::CloneEvent::Phase(update)));
    }
    events.extend(relay.event(chunk(
        evolgit_git::OutputStream::Stderr,
        "remote: Enumerating objects: more than the cap shows\n",
    )));
    events.extend(relay.finish());
    events.push(CloneEventDto::Finished {
        result: Box::new(CloneFinalDto::cloned(
            cloned_repository(),
            PathDto::from(GitPath::from("/home/user/dev/parser")),
        )),
    });
    assert!(events
        .iter()
        .any(|event| matches!(event, CloneEventDto::OutputCapped { .. })));
    assert!(events.iter().any(|event| matches!(
        event,
        CloneEventDto::Phase {
            phase: ClonePhaseDto::Receiving,
            percent: 42,
            done: Some(42),
            total: Some(100),
        }
    )));
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, CloneEventDto::Finished { .. }))
            .count(),
        1
    );
    assert_fixture("clone-events.json", events);
}

/// Every way a clone can end.
#[test]
fn clone_outcome_fixture() {
    let plan = clone_plan(
        "/home/user/dev",
        "parser",
        "https://git.example.invalid/owner/parser.git",
    );
    let typed = plan.to_plan().unwrap();
    // These are synthetic POSIX outcomes, regardless of the host running the test.
    let destination = Path::new("/home/user/dev/parser");
    let outcome = |status| CloneOutcome {
        plan: typed.clone(),
        status,
        destination: destination.to_path_buf(),
        disk: DestinationAfter::Nothing,
        phases: Vec::new(),
        output: RetainedOutput::default(),
        cancel_incomplete: false,
    };
    let mut cancelled = outcome(CloneStatus::Cancelled);
    cancelled.disk = DestinationAfter::EmptyDirectory;
    let mut failed = outcome(CloneStatus::Failed {
        failure: CloneFailure::Authentication,
        code: Some(128),
    });
    failed.disk = DestinationAfter::Partial {
        entries: 1,
        cleanup_error: "Permission denied (os error 13)".into(),
    };
    failed.output = RetainedOutput {
        stdout: Vec::new(),
        stderr: b"remote: Invalid username or password.\nfatal: Authentication failed\n".to_vec(),
        truncated: false,
    };
    let mut incomplete = outcome(CloneStatus::CancelIncomplete);
    incomplete.cancel_incomplete = true;
    let outcomes = vec![
        CloneFinalDto::cloned(cloned_repository(), PathDto::of_path(destination)),
        CloneFinalDto::of_outcome(
            &outcome(CloneStatus::HostKeyRequired {
                report: host_key_report(HostKeyState::Unknown),
            }),
            EnvironmentDto::Native,
        ),
        CloneFinalDto::of_outcome(
            &outcome(CloneStatus::HostKeyChanged {
                report: host_key_report(HostKeyState::Changed),
            }),
            EnvironmentDto::Native,
        ),
        CloneFinalDto::of_outcome(&failed, EnvironmentDto::Native),
        CloneFinalDto::of_outcome(&cancelled, EnvironmentDto::Native),
        CloneFinalDto::of_outcome(&incomplete, EnvironmentDto::Native),
        CloneFinalDto::error_of(IpcError::clone_in_distribution_unavailable()),
        CloneFinalDto::error_of(IpcError::clone_busy()),
    ];
    assert!(outcomes
        .iter()
        .any(|outcome| matches!(outcome, CloneFinalDto::Failed { code, .. } if code == "clone_authentication_failed")));
    assert_fixture("clone-outcomes.json", outcomes);
}

#[test]
fn host_key_report_fixture() {
    assert_fixture(
        "host-key-report.json",
        [
            HostKeyReportDto::of(
                &host_key_report(HostKeyState::Unknown),
                EnvironmentDto::Native,
            ),
            HostKeyReportDto::of(
                &host_key_report(HostKeyState::Changed),
                EnvironmentDto::Wsl {
                    distro: "Debian".into(),
                },
            ),
        ],
    );
    assert!(host_key_report(HostKeyState::Unknown).keys.len() == 2);
}

/// The answer of accepting one host key: written, already known, or refused.
#[test]
fn accept_host_key_fixture() {
    assert_fixture(
        "accept-host-key.json",
        [
            AcceptHostKeyDto::of(Ok(Acceptance::Written {
                path: "/home/user/.ssh/known_hosts".into(),
            })),
            AcceptHostKeyDto::of(Ok(Acceptance::AlreadyKnown)),
            AcceptHostKeyDto::of(Err(SshError::FingerprintMismatch {
                accepted: "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n".into(),
                presented: vec!["SHA256:9zY8xW7vU6tS5rQ4pO3nM2lK1jI0hG9fE8dC7bA6zY5x".into()],
            })),
            AcceptHostKeyDto::of(Err(SshError::ChangedKey {
                host: "git.example.invalid".into(),
                port: 2222,
                key_type: "ssh-ed25519".into(),
            })),
        ],
    );
}

fn recent_entry(
    name: &str,
    environment: EnvironmentDto,
    root: &[u8],
    last_opened_at: u64,
) -> RecentRepositoryDto {
    RecentRepositoryDto {
        name: name.into(),
        environment,
        path: path(root).into(),
        last_opened_at,
    }
}

#[test]
fn recent_repositories_fixture() {
    assert_fixture(
        "recent-repositories.json",
        vec![
            recent_entry(
                "evolgit",
                EnvironmentDto::Native,
                b"/home/user/dev/evolgit",
                1_765_440_600_000,
            ),
            recent_entry(
                "parser",
                EnvironmentDto::Wsl {
                    distro: "Debian".into(),
                },
                b"/home/user/work/parser",
                1_765_437_000_000,
            ),
            recent_entry(
                "notes",
                EnvironmentDto::Native,
                br"C:\dev\notes",
                1_765_350_000_000,
            ),
        ],
    );
}

#[test]
fn location_check_fixture() {
    use evolgit_wire::dto::LocationCheckStateDto::{
        DistributionNotEnabled, MissingFolder, NotARepository, Ready, Subfolder, Worktree,
    };
    let native = || EnvironmentDto::Native;
    let debian = || EnvironmentDto::Wsl {
        distro: "Debian".into(),
    };
    let root = |bytes: &[u8]| PathDto::from(path(bytes));
    let answers = vec![
        LocationCheckDto::found(Ready, native(), root(b"/home/user/dev/evolgit"), vec![]),
        LocationCheckDto::already_open(
            native(),
            "r1".into(),
            root(b"/home/user/dev/evolgit"),
            vec![],
        ),
        // A linked worktree's own folder, served by the distribution's agent.
        LocationCheckDto::found(Worktree, debian(), root(b"/home/u/repo/topic"), vec![]),
        LocationCheckDto::found(Subfolder, native(), root(b"/home/user/work/parser"), vec![]),
        // A Clone destination that already holds the clone of the URL it asked about (`T14`).
        LocationCheckDto::already_cloned(native(), root(b"/home/user/dev/evolgit"), vec![]),
        LocationCheckDto::without_repository(NotARepository, native(), vec![]),
        // A Windows mount inside a distribution: slow, and not there.
        LocationCheckDto::without_repository(
            MissingFolder,
            debian(),
            vec![WarningDto::SlowWindowsMount],
        ),
        LocationCheckDto::without_repository(
            DistributionNotEnabled,
            EnvironmentDto::Wsl {
                distro: "Ubuntu-24.04".into(),
            },
            vec![],
        ),
        {
            let mut linked = LocationCheckDto::found(
                Worktree,
                native(),
                root(b"C:/Users/user/evolgit-t16/repo-wt"),
                vec![],
            );
            linked.worktree_repository_root = Some(root(b"C:/Users/user/evolgit-t16/repo"));
            linked
        },
        {
            let mut occupied =
                LocationCheckDto::without_repository(NotARepository, native(), vec![]);
            occupied.destination_not_empty = Some(true);
            occupied
        },
    ];
    assert_fixture("location-check.json", answers);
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

fn plan(message: &str) -> CommitPlanDto {
    CommitPlanDto {
        message: message.into(),
        mode: CommitModeDto::New,
        reset_author: false,
        skip_hooks: false,
        sign_off: false,
        signing: SigningDto::FollowConfig,
        allow_empty: false,
        co_authors: vec![],
    }
}

#[test]
fn commit_plan_fixture() {
    assert_fixture(
        "commit-plan.json",
        [
            plan("Add the parser"),
            CommitPlanDto {
                mode: CommitModeDto::Reword,
                reset_author: true,
                skip_hooks: true,
                sign_off: true,
                signing: SigningDto::Sign,
                allow_empty: true,
                co_authors: vec!["Example User <user@example.invalid>".into()],
                ..plan("Reword the parser\n\nWith a body.\n")
            },
            CommitPlanDto {
                mode: CommitModeDto::Amend,
                signing: SigningDto::NoSign,
                ..plan("Amend the parser")
            },
        ],
    );
}

fn staged(files: Vec<FileChange>) -> StagedSummary {
    let count = |kind| files.iter().filter(|file| file.kind == kind).count();
    StagedSummary {
        counts: StagedCounts {
            total: files.len(),
            added: count(ChangeKind::Added),
            modified: count(ChangeKind::Modified),
            deleted: count(ChangeKind::Deleted),
            renamed: count(ChangeKind::Renamed),
            copied: count(ChangeKind::Copied),
            type_changed: count(ChangeKind::TypeChanged),
        },
        files,
    }
}

fn context(branch: BranchInfo, files: Vec<FileChange>) -> CommitContext {
    CommitContext {
        snapshot: WriteSnapshot::from_status(&StatusReport {
            branch: branch.clone(),
            ..StatusReport::default()
        }),
        branch,
        staged: staged(files),
        tip: None,
        identity: Err(IdentityUnset {
            missing_name: false,
            missing_email: false,
        }),
        signing: SigningConfig {
            gpgsign: false,
            format: GpgFormat::OpenPgp,
            has_signing_key: false,
        },
    }
}

#[test]
fn commit_context_fixture() {
    let change = |name: &[u8], kind| FileChange {
        path: path(name),
        kind,
        original_path: None,
    };
    let branch = BranchInfo {
        oid: Some("0123456789abcdef0123456789abcdef01234567".into()),
        head: BranchHead::Named("topic".into()),
        upstream: Some("origin/topic".into()),
        ahead_behind: Some(AheadBehind {
            ahead: 0,
            behind: 0,
        }),
    };
    let ready = CommitContext {
        tip: Some(TipCommit {
            sha: "0123456789abcdef0123456789abcdef01234567".into(),
            subject: "Add the parser".into(),
            body: "It reads the input.\n\nSigned-off-by: Example User <user@example.invalid>"
                .into(),
            published: true,
        }),
        identity: Ok(evolgit_core::commit_context::AuthorIdentity {
            name: "Example User".into(),
            email: "user@example.invalid".into(),
        }),
        signing: SigningConfig {
            gpgsign: true,
            format: GpgFormat::Ssh,
            has_signing_key: true,
        },
        ..context(
            branch,
            vec![
                change(b"src/parser.rs", ChangeKind::Added),
                change(b"README.md", ChangeKind::Modified),
                change(b"old.txt", ChangeKind::Deleted),
            ],
        )
    };
    // An unborn branch with no identity and an unknown signing format.
    let unborn = CommitContext {
        signing: SigningConfig {
            gpgsign: false,
            format: GpgFormat::Other("sm2".into()),
            has_signing_key: false,
        },
        identity: Err(IdentityUnset {
            missing_name: true,
            missing_email: false,
        }),
        ..context(
            BranchInfo {
                oid: None,
                head: BranchHead::Named("main".into()),
                upstream: None,
                ahead_behind: None,
            },
            vec![],
        )
    };
    assert_fixture(
        "commit-context.json",
        [
            CommitContextDto::new(ready, "3f9c1e7a52b84d06a1e5c7d2b9f40836".into()),
            CommitContextDto::new(unborn, "8d2b6f41c07e93a5b1d4e6f208c5a739".into()),
        ],
    );
}

#[test]
fn commit_preview_and_started_fixtures() {
    assert_fixture(
        "commit-preview.json",
        CommitPreviewDto::from(CommitPreview {
            argv: vec![],
            command:
                "git -c color.ui=false --no-pager -C '/repo/main' commit -F - --amend --only -s"
                    .into(),
            message: "Reword\n\nCo-authored-by: Example User <user@example.invalid>\n".into(),
        }),
    );
    assert_fixture(
        "commit-started.json",
        CommitStartedDto {
            operation_id: "op1".into(),
        },
    );
}

#[test]
fn commit_event_fixture() {
    use evolgit_git::{OutputChunk, OutputStream};
    let chunk = |stream, text: &str| OutputChunk {
        stream,
        bytes: text.as_bytes().to_vec(),
    };
    let mut relay = OutputRelay::with_cap(40);
    let mut events = Vec::new();
    events.extend(relay.event(CommitEvent::WaitingForLock {
        attempt: 1,
        max: 5,
        path: "/repo/.git/index.lock".into(),
    }));
    events.extend(relay.push(chunk(OutputStream::Stdout, "running pre-commit\n")));
    events.extend(relay.push(chunk(OutputStream::Stderr, "lint: 2 problems\n")));
    events.extend(relay.push(chunk(OutputStream::Stdout, "never shown\n")));
    events.extend(relay.finish());
    let head = |oid: &str| Ok(Some(oid.to_owned()));
    let oid = "0123456789abcdef0123456789abcdef01234567";
    let report = |result| {
        CommitFinalDto::from_report(CommitReport {
            result,
            output: RetainedOutput {
                stdout: b"running pre-commit\n".to_vec(),
                stderr: b"lint: 2 problems\n".to_vec(),
                truncated: false,
            },
            index_changed: None,
            tree_check_failed: false,
        })
    };
    // A hook staged files before Cancel stopped it; a reword whose tree could not be compared.
    let staged_by_hook = CommitFinalDto::from_report(CommitReport {
        result: CommitResult::Cancelled {
            head: head(oid),
            head_moved: Some(false),
        },
        output: RetainedOutput::default(),
        index_changed: Some(true),
        tree_check_failed: false,
    });
    let unchecked_reword = CommitFinalDto::from_report(CommitReport {
        result: CommitResult::Committed {
            head: head(oid),
            cancel_incomplete: false,
        },
        output: RetainedOutput::default(),
        index_changed: None,
        tree_check_failed: true,
    });
    let finals = [
        staged_by_hook,
        unchecked_reword,
        report(CommitResult::Committed {
            head: head(oid),
            cancel_incomplete: false,
        }),
        report(CommitResult::Committed {
            head: Err(CoreError::NotARepository),
            cancel_incomplete: true,
        }),
        report(CommitResult::Failed { code: Some(1) }),
        report(CommitResult::Failed { code: None }),
        report(CommitResult::Cancelled {
            head: head(oid),
            head_moved: Some(false),
        }),
        report(CommitResult::CancelIncomplete {
            head: Ok(None),
            head_moved: None,
        }),
        report(CommitResult::RewordChangedTree {
            new_head: oid.into(),
        }),
        CommitFinalDto::from_error(CoreError::IdentityUnset {
            missing_name: false,
            missing_email: true,
        }),
        CommitFinalDto::from_error(CoreError::IndexLocked {
            lock_path: "/repo/.git/index.lock".into(),
        }),
        CommitFinalDto::from_error(CoreError::StaleSnapshot {
            drift: Box::new(SnapshotDrift {
                head: Some(HeadChange {
                    before: HeadSnapshot {
                        head: BranchHead::Named("main".into()),
                        oid: Some(oid.into()),
                    },
                    after: HeadSnapshot {
                        head: BranchHead::Detached,
                        oid: None,
                    },
                }),
                staged_added: vec![path(b"new.txt")],
                staged_removed: vec![path(b"gone.txt")],
                staged_changed: vec![path(b"changed.txt")],
            }),
        }),
    ];
    events.extend(
        finals
            .into_iter()
            .map(|result| CommitEventDto::Finished { result }),
    );
    assert!(events
        .iter()
        .any(|event| matches!(event, CommitEventDto::OutputCapped { .. })));
    assert!(events.iter().any(|event| matches!(
        event,
        CommitEventDto::Output {
            stream: OutputStreamDto::Stderr,
            ..
        }
    )));
    assert_fixture("commit-events.json", events);
}

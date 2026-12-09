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
    dto::{
        AgentStatusDto, BranchDto, BranchHeadDto, EnableEnvironmentDto, EnvironmentDto,
        EnvironmentEntryDto, EnvironmentKindDto, EnvironmentStateDto, GitDto, InstallAgentDto,
        RepositoryDto, WarningDto, WorktreeDto, WorktreeStatusDto, WslProblemDto,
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
            "The EvolGit agent speaks protocol version 1; this app needs version 2",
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

#![allow(clippy::unwrap_used)]

use evolgit_core::CoreError;

use crate::{
    base64,
    error::IpcError,
    input::{
        check_repository_path, decode_worktree_path, MAX_PATH_BYTES, MAX_RAW_BYTES,
        MAX_RESPONSE_LINE_BYTES,
    },
};

fn code<T: std::fmt::Debug>(result: Result<T, IpcError>) -> String {
    result.unwrap_err().code
}

#[test]
fn base64_standard_padded_and_strict() {
    for (bytes, encoded) in [
        (b"".as_slice(), ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
    ] {
        assert_eq!(base64::encode(bytes), encoded);
        assert_eq!(base64::decode(encoded).as_deref(), Some(bytes));
    }
    let bytes = (0..=u8::MAX).collect::<Vec<_>>();
    assert_eq!(base64::decode(&base64::encode(&bytes)).unwrap(), bytes);
    for invalid in [
        "Zg", "Zg=", "Zg===", "Zg=A", "Zg==AAAA", "=AAA", "Zm9=", "Zh==", "AAAA\n", "____", "éé",
    ] {
        assert_eq!(base64::decode(invalid), None, "accepted {invalid:?}");
    }
}

#[test]
fn repository_path_limit_is_4096_bytes() {
    assert_eq!((MAX_PATH_BYTES, MAX_RAW_BYTES), (4096, 16 * 1024));
    assert!(check_repository_path(&"a".repeat(MAX_PATH_BYTES)).is_ok());
    // The limit counts bytes, not characters.
    assert_eq!(
        code(check_repository_path(&"é".repeat(MAX_PATH_BYTES / 2 + 1))),
        "invalid_path"
    );
    assert_eq!(
        code(check_repository_path(&"a".repeat(MAX_PATH_BYTES + 1))),
        "invalid_path"
    );
}

#[test]
fn worktree_path_is_non_empty_base64_without_nul_and_within_16_kib() {
    assert_eq!(decode_worktree_path("L2E=").unwrap().as_bytes(), b"/a");
    for invalid in ["", "%%%=", "LwA=", &"A".repeat(MAX_RAW_BYTES + 4)] {
        assert_eq!(code(decode_worktree_path(invalid)), "invalid_path");
    }
    assert!(decode_worktree_path(&"L".repeat(MAX_RAW_BYTES)).is_ok());
}

#[test]
fn ipc_errors_carry_the_core_code_and_message() {
    let error = IpcError::from(CoreError::NotARepository);
    assert_eq!(error.code, "not_a_repository");
    assert_eq!(error.message, CoreError::NotARepository.to_string());
    let unknown = IpcError::unknown_repository();
    assert_eq!(
        unknown,
        IpcError::new("unknown_repository", "Repository is not open")
    );
}

/// The IPC fixtures are the wire contract: what the agent serialises, the
/// client must read back unchanged.
#[test]
fn dtos_round_trip_through_the_ipc_fixtures() {
    use crate::{
        commit::{
            CommitContextDto, CommitEventDto, CommitPlanDto, CommitPreviewDto, CommitStartedDto,
        },
        dto::{LocationCheckDto, OpenRepositoryDto, RepositoryDto, WorktreeDto, WorktreeStatusDto},
        environments::{EnableEnvironmentDto, EnvironmentEntryDto, InstallAgentDto},
    };
    use serde::{de::DeserializeOwned, Serialize};

    fn round_trip<T: DeserializeOwned + Serialize>(name: &str) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../src-tauri/tests/fixtures/ipc")
            .join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        let fixture: serde_json::Value = serde_json::from_str(&text).unwrap();
        let dto: T = serde_json::from_value(fixture.clone()).unwrap_or_else(|error| {
            panic!("{name}: {error}");
        });
        assert_eq!(serde_json::to_value(dto).unwrap(), fixture, "{name}");
    }

    round_trip::<RepositoryDto>("repository-main.json");
    round_trip::<RepositoryDto>("repository-linked.json");
    round_trip::<RepositoryDto>("repository-wsl.json");
    round_trip::<Vec<OpenRepositoryDto>>("open-repository.json");
    round_trip::<Vec<EnvironmentEntryDto>>("environments.json");
    round_trip::<Vec<EnvironmentEntryDto>>("environments-tool-owned.json");
    round_trip::<Vec<EnvironmentEntryDto>>("environments-checked.json");
    round_trip::<Vec<EnvironmentEntryDto>>("environments-wsl-problem.json");
    round_trip::<Vec<EnvironmentEntryDto>>("environments-wsl-unavailable.json");
    round_trip::<Vec<EnableEnvironmentDto>>("enable-environment.json");
    round_trip::<Vec<InstallAgentDto>>("install-agent.json");
    round_trip::<Vec<WorktreeDto>>("worktrees.json");
    round_trip::<Vec<LocationCheckDto>>("location-check.json");
    round_trip::<WorktreeStatusDto>("status.json");
    round_trip::<Vec<CommitPlanDto>>("commit-plan.json");
    round_trip::<Vec<CommitContextDto>>("commit-context.json");
    round_trip::<CommitPreviewDto>("commit-preview.json");
    round_trip::<CommitStartedDto>("commit-started.json");
    round_trip::<Vec<CommitEventDto>>("commit-events.json");
}

#[test]
fn the_response_line_limit_is_32_mib_and_has_a_stable_error_code() {
    assert_eq!(MAX_RESPONSE_LINE_BYTES, 32 * 1024 * 1024);
    let error = IpcError::response_too_large("too big");
    assert_eq!(
        (error.code.as_str(), error.message.as_str()),
        ("response_too_large", "too big")
    );
}

#[test]
fn the_recent_list_fixture_round_trips() {
    use crate::recent::RecentRepositoryDto;

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../src-tauri/tests/fixtures/ipc/recent-repositories.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let fixture: serde_json::Value = serde_json::from_str(&text).unwrap();
    let entries: Vec<RecentRepositoryDto> = serde_json::from_value(fixture.clone()).unwrap();
    assert_eq!(serde_json::to_value(entries).unwrap(), fixture);
}

/// The Recent list is the user's local paths: it holds exactly the four fields
/// the file and the IPC answer need, so no credential and no repository content
/// can ever travel in it.
#[test]
fn a_recent_entry_holds_a_name_an_environment_a_path_and_a_time_and_nothing_else() {
    use crate::{
        dto::{GitDto, LocationDto, PathDto, RepositoryDto},
        environments::EnvironmentDto,
        recent::RecentRepositoryDto,
    };
    use evolgit_git::path::GitPath;

    fn repository(root: &[u8], environment: EnvironmentDto) -> RepositoryDto {
        RepositoryDto {
            id: "r1".into(),
            root: GitPath::from(root.to_vec()).into(),
            common_dir: GitPath::from(b"/repo/main/.git".to_vec()).into(),
            kind: "normal".into(),
            is_linked_worktree: false,
            location: LocationDto::Native,
            environment,
            warnings: vec![],
            git: GitDto {
                version: "git version 2.53.0".into(),
                supports_path_format_absolute: true,
                supports_worktree_list_z: true,
            },
        }
    }
    let entry = RecentRepositoryDto::opened(
        &repository(b"/home/user/dev/evolgit", EnvironmentDto::Native),
        1_765_440_600_000,
    );
    assert_eq!(entry.name, "evolgit");
    assert_eq!(entry.environment, EnvironmentDto::Native);
    assert_eq!(
        entry.path,
        PathDto {
            display: "/home/user/dev/evolgit".into(),
            raw: "L2hvbWUvdXNlci9kZXYvZXZvbGdpdA==".into(),
        }
    );
    assert_eq!(entry.last_opened_at, 1_765_440_600_000);
    let mut keys: Vec<_> = serde_json::to_value(&entry)
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    keys.sort();
    assert_eq!(keys, ["environment", "lastOpenedAt", "name", "path"]);
    // A repository served by a distribution keeps its name and names the distribution.
    let served = RecentRepositoryDto::opened(
        &repository(
            b"/home/user/work/parser",
            EnvironmentDto::Wsl {
                distro: "Debian".into(),
            },
        ),
        2,
    );
    assert_eq!(served.name, "parser");
    assert_eq!(
        served.environment,
        EnvironmentDto::Wsl {
            distro: "Debian".into()
        }
    );
}

#[test]
fn a_recent_name_is_the_last_component_of_the_root() {
    use crate::{
        dto::{GitDto, LocationDto, RepositoryDto},
        environments::EnvironmentDto,
        recent::RecentRepositoryDto,
    };
    use evolgit_git::path::GitPath;

    fn name(root: &[u8]) -> String {
        RecentRepositoryDto::opened(
            &RepositoryDto {
                id: "r1".into(),
                root: GitPath::from(root.to_vec()).into(),
                common_dir: GitPath::from(b"/repo/main/.git".to_vec()).into(),
                kind: "normal".into(),
                is_linked_worktree: false,
                location: LocationDto::Native,
                environment: EnvironmentDto::Native,
                warnings: vec![],
                git: GitDto {
                    version: "git version 2.53.0".into(),
                    supports_path_format_absolute: true,
                    supports_worktree_list_z: true,
                },
            },
            0,
        )
        .name
    }
    assert_eq!(name(b"/home/user/dev/evolgit"), "evolgit");
    assert_eq!(name(b"/home/user/dev/evolgit/"), "evolgit");
    assert_eq!(name(br"C:\dev\notes"), "notes");
    assert_eq!(name(b"//wsl.localhost/Debian/home/user/repo"), "repo");
    // Nothing to take: the whole display, never an empty name.
    assert_eq!(name(b"/"), "/");
}

#[test]
fn two_recent_entries_are_the_same_repository_by_environment_and_path() {
    use crate::{dto::PathDto, environments::EnvironmentDto, recent::RecentRepositoryDto};

    let entry = |environment: EnvironmentDto, display: &str, raw: &str| RecentRepositoryDto {
        name: "repo".into(),
        environment,
        path: PathDto {
            display: display.into(),
            raw: raw.into(),
        },
        last_opened_at: 1,
    };
    let native = entry(EnvironmentDto::Native, "/repo/main", "L3JlcG8vbWFpbg==");
    let debian = entry(
        EnvironmentDto::Wsl {
            distro: "Debian".into(),
        },
        "/repo/main",
        "L3JlcG8vbWFpbg==",
    );
    let ubuntu = entry(
        EnvironmentDto::Wsl {
            distro: "Ubuntu".into(),
        },
        "/repo/main",
        "L3JlcG8vbWFpbg==",
    );
    let other_path = entry(EnvironmentDto::Native, "/repo/other", "L3JlcG8vb3RoZXI=");
    assert!(native.same_repository(&native));
    assert!(debian.same_repository(&debian));
    // The same Linux path in two distributions is two repositories.
    assert!(!native.same_repository(&debian));
    assert!(!debian.same_repository(&ubuntu));
    assert!(!native.same_repository(&other_path));
    // The raw bytes decide, not the display (a lossy display can repeat).
    let lossy = entry(EnvironmentDto::Native, "/repo/main", "L3JlcG8vbWFp/g==");
    assert!(!native.same_repository(&lossy));
}

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use evolgit_git::{
    Acceptance, CloneError, CloneEvent, CloneFailure, CloneOutcome, ClonePhase, ClonePlan,
    ClonePlanError, CloneStatus, DestinationAfter, GitError, HostKeyReport, HostKeyState,
    OutputChunk, OutputStream, PhaseUpdate, RetainedOutput, SshError, SshKey,
};

use super::*;
use crate::{
    base64, dto::PathDto, dto::PathStateDto, environments::EnvironmentDto,
    output::StreamedOutputDto,
};

fn plan() -> ClonePlanDto {
    ClonePlanDto {
        parent: "/home/user/dev".into(),
        folder: "repo".into(),
        url: "https://git.example.invalid/owner/repo.git".into(),
    }
}

fn typed() -> ClonePlan {
    plan().to_plan().unwrap()
}

fn code<T: std::fmt::Debug>(result: Result<T, IpcError>) -> String {
    let error = result.unwrap_err();
    assert!(!error.message.is_empty());
    error.code
}

fn key(key_type: &str, fingerprint: &str) -> SshKey {
    SshKey {
        key_type: key_type.into(),
        fingerprint_sha256: format!("SHA256:{fingerprint}"),
        public_key: format!("{key_type} AAAAB3NzaC1yc2E={fingerprint}"),
    }
}

fn report(state: HostKeyState) -> HostKeyReport {
    HostKeyReport {
        host: "git.example.invalid".into(),
        port: 2222,
        user: Some("git".into()),
        state,
        keys: vec![key("ssh-ed25519", "presented")],
        user_known_hosts: Some(PathBuf::from("/home/user/.ssh/known_hosts")),
    }
}

fn outcome(status: CloneStatus) -> CloneOutcome {
    CloneOutcome {
        plan: typed(),
        status,
        // This is a POSIX wire sample, not a path joined on the test host.
        destination: PathBuf::from("/home/user/dev/repo"),
        disk: DestinationAfter::Nothing,
        phases: Vec::new(),
        output: RetainedOutput::default(),
        cancel_incomplete: false,
    }
}

#[test]
fn a_plan_dto_becomes_the_typed_plan_git_runs() {
    let typed = typed();
    assert_eq!(
        typed.source.url,
        "https://git.example.invalid/owner/repo.git"
    );
    assert_eq!(typed.parent, PathBuf::from("/home/user/dev"));
    assert_eq!(typed.folder, "repo");
    assert_eq!(
        typed.destination(),
        PathBuf::from("/home/user/dev").join("repo")
    );
    // The plan travels back with every outcome, unchanged.
    assert_eq!(ClonePlanDto::of_plan(&typed), plan());
}

#[test]
fn an_unusable_plan_is_refused_with_its_stable_code() {
    // Nothing can be run with these, and nothing was written.
    for (unusable, expected) in [
        (
            ClonePlanDto {
                url: "  ".into(),
                ..plan()
            },
            "invalid_clone_plan",
        ),
        (
            ClonePlanDto {
                url: "gopher://host/repo".into(),
                ..plan()
            },
            "invalid_clone_plan",
        ),
        (
            ClonePlanDto {
                folder: "../repo".into(),
                ..plan()
            },
            "invalid_clone_plan",
        ),
        (
            ClonePlanDto {
                folder: String::new(),
                ..plan()
            },
            "invalid_clone_plan",
        ),
        (
            ClonePlanDto {
                parent: String::new(),
                ..plan()
            },
            "invalid_clone_plan",
        ),
        // The destination is state on disk: only the runner can refuse it, and the
        // code is the one the screen shows for a folder that is not empty.
        (
            ClonePlanDto {
                parent: "a".repeat(MAX_CLONE_PARENT_BYTES + 1),
                ..plan()
            },
            "invalid_clone_plan",
        ),
        (
            ClonePlanDto {
                url: "u".repeat(MAX_CLONE_SOURCE_BYTES + 1),
                ..plan()
            },
            "invalid_clone_plan",
        ),
        (
            ClonePlanDto {
                folder: "f".repeat(MAX_CLONE_FOLDER_BYTES + 1),
                ..plan()
            },
            "invalid_clone_plan",
        ),
    ] {
        assert_eq!(code(unusable.to_plan()), expected, "{unusable:?}");
    }
    // A plan Git's own rules refuse keeps its own code.
    assert_eq!(
        code::<ClonePlan>(Err(ClonePlanError::DestinationExists {
            path: PathBuf::from("/home/user/dev/repo")
        }
        .into())),
        "clone_destination_not_empty"
    );
}

#[test]
fn every_failure_kind_has_a_stable_code() {
    assert_eq!(
        [
            CloneFailure::Authentication,
            CloneFailure::Network,
            CloneFailure::NotFound,
            CloneFailure::DestinationExists,
            CloneFailure::HostKey,
            CloneFailure::Other,
        ]
        .map(failure_code),
        [
            "clone_authentication_failed",
            "clone_network_unreachable",
            "clone_repository_not_found",
            "clone_destination_not_empty",
            "clone_host_key_unknown",
            "clone_failed",
        ]
    );
}

#[test]
fn a_failed_clone_reports_its_kind_its_output_and_the_inputs_it_ran_with() {
    let mut failed = outcome(CloneStatus::Failed {
        failure: CloneFailure::Authentication,
        code: Some(128),
    });
    failed.disk = DestinationAfter::EmptyDirectory;
    failed.output = RetainedOutput {
        stdout: Vec::new(),
        stderr: b"fatal: Authentication failed\n".to_vec(),
        truncated: false,
    };
    let result = CloneFinalDto::of_outcome(&failed, EnvironmentDto::Native);
    let CloneFinalDto::Failed {
        code,
        exit_code,
        output,
        inputs,
    } = &result
    else {
        panic!("not a failure: {result:?}");
    };
    assert_eq!(code, "clone_authentication_failed");
    assert_eq!(*exit_code, Some(128));
    assert_eq!(output.stderr, "fatal: Authentication failed\n");
    // A failure never loses the URL, the destination or what it left there.
    assert_eq!(inputs.plan, plan());
    assert_eq!(inputs.destination.display, "/home/user/dev/repo");
    assert_eq!(inputs.disk, DestinationAfterDto::EmptyDirectory);
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        serde_json::json!({
            "outcome": "failed",
            "code": "clone_authentication_failed",
            "exitCode": 128,
            "output": { "stdout": "", "stderr": "fatal: Authentication failed\n", "truncated": false },
            "plan": {
                "parent": "/home/user/dev",
                "folder": "repo",
                "url": "https://git.example.invalid/owner/repo.git",
            },
            "destination": { "display": "/home/user/dev/repo", "raw": "L2hvbWUvdXNlci9kZXYvcmVwbw==" },
            "disk": { "state": "emptyDirectory" },
        })
    );
    // A signal ended Git: there is no exit code to show.
    let signalled = CloneFinalDto::of_outcome(
        &outcome(CloneStatus::Failed {
            failure: CloneFailure::Other,
            code: None,
        }),
        EnvironmentDto::Native,
    );
    assert_eq!(
        serde_json::to_value(&signalled).unwrap().get("exitCode"),
        None
    );
}

#[test]
fn cancelled_and_cancel_incomplete_are_distinct_outcomes_with_what_they_left() {
    let mut cancelled = outcome(CloneStatus::Cancelled);
    cancelled.disk = DestinationAfter::Partial {
        entries: 2,
        cleanup_error: "Permission denied (os error 13)".into(),
    };
    let stopped = CloneFinalDto::of_outcome(&cancelled, EnvironmentDto::Native);
    let CloneFinalDto::Cancelled { inputs } = &stopped else {
        panic!("not cancelled: {stopped:?}");
    };
    assert_eq!(
        inputs.disk,
        DestinationAfterDto::Partial {
            entries: 2,
            cleanup_error: "Permission denied (os error 13)".into(),
        }
    );
    assert_eq!(
        serde_json::to_value(&stopped).unwrap()["outcome"],
        "cancelled"
    );
    let incomplete = CloneFinalDto::of_outcome(
        &outcome(CloneStatus::CancelIncomplete),
        EnvironmentDto::Native,
    );
    assert!(
        matches!(incomplete, CloneFinalDto::CancelIncomplete { .. }),
        "{incomplete:?}"
    );
    assert_eq!(
        serde_json::to_value(&incomplete).unwrap()["outcome"],
        "cancelIncomplete"
    );
}

#[test]
fn a_host_key_nothing_trusted_reports_what_the_screen_shows() {
    for (status, expected_outcome, expected_state) in [
        (
            CloneStatus::HostKeyRequired {
                report: report(HostKeyState::Unknown),
            },
            "hostKeyRequired",
            "unknown",
        ),
        (
            CloneStatus::HostKeyChanged {
                report: report(HostKeyState::Changed),
            },
            "hostKeyChanged",
            "changed",
        ),
    ] {
        let result = CloneFinalDto::of_outcome(&outcome(status), EnvironmentDto::Native);
        let (outcome_name, report) = match &result {
            CloneFinalDto::HostKeyRequired { report } => ("hostKeyRequired", report),
            CloneFinalDto::HostKeyChanged { report } => ("hostKeyChanged", report),
            other => panic!("not a host-key answer: {other:?}"),
        };
        assert_eq!(outcome_name, expected_outcome);
        // The screen shows host, port, key type, fingerprint, environment and the file
        // an acceptance would write; the key material never leaves the core.
        assert_eq!(report.host, "git.example.invalid");
        assert_eq!(report.port, 2222);
        assert_eq!(report.user.as_deref(), Some("git"));
        assert_eq!(report.environment, EnvironmentDto::Native);
        assert_eq!(
            report.keys,
            [SshKeyDto {
                key_type: "ssh-ed25519".into(),
                fingerprint_sha256: "SHA256:presented".into(),
            }]
        );
        assert_eq!(
            report
                .known_hosts
                .as_ref()
                .map(|path| path.display.as_str()),
            Some("/home/user/.ssh/known_hosts")
        );
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(value["outcome"], expected_outcome);
        assert_eq!(value["report"]["state"], expected_state);
        assert_eq!(
            value["report"]["keys"][0],
            serde_json::json!({
                "keyType": "ssh-ed25519",
                "fingerprintSha256": "SHA256:presented",
            })
        );
        assert!(value["report"]["keys"][0].get("publicKey").is_none());
    }
    // An environment that names no known_hosts writes none, and says so.
    let mut unnamed = report(HostKeyState::Unknown);
    unnamed.user_known_hosts = None;
    let result = CloneFinalDto::of_outcome(
        &outcome(CloneStatus::HostKeyRequired { report: unnamed }),
        EnvironmentDto::Wsl {
            distro: "Debian".into(),
        },
    );
    let CloneFinalDto::HostKeyRequired { report } = &result else {
        panic!("not a host-key answer: {result:?}");
    };
    assert!(report.known_hosts.is_none());
    assert_eq!(
        report.environment,
        EnvironmentDto::Wsl {
            distro: "Debian".into()
        }
    );
}

#[test]
fn a_clone_that_stopped_before_a_repository_was_opened_says_so() {
    // The app opens a finished clone before reporting it (D5); this arm is a
    // guard for a caller that forgot.
    let result = CloneFinalDto::of_outcome(&outcome(CloneStatus::Cloned), EnvironmentDto::Native);
    let CloneFinalDto::Error { code, message } = &result else {
        panic!("not an error: {result:?}");
    };
    assert_eq!(code, "internal_error");
    assert!(!message.is_empty());
    let opened = CloneFinalDto::cloned(
        RepositoryDto::from_repository("r1".into(), repository()),
        PathDto::of_path(&typed().destination()),
    );
    assert_eq!(serde_json::to_value(&opened).unwrap()["outcome"], "cloned");
}

fn repository() -> evolgit_core::Repository {
    use evolgit_core::{LocationKind, Repository, RepositoryKind};
    use evolgit_git::{GitCapabilities, GitVersion};
    Repository {
        root: evolgit_git::path::GitPath::from("/home/user/dev/repo"),
        common_dir: evolgit_git::path::GitPath::from("/home/user/dev/repo/.git"),
        kind: RepositoryKind::Normal,
        is_linked_worktree: false,
        location: LocationKind::Native,
        warnings: vec![],
        git: GitCapabilities {
            version: GitVersion {
                major: 2,
                minor: 53,
                patch: 0,
                raw: "git version 2.53.0".into(),
            },
            supports_path_format_absolute: true,
            supports_worktree_list_z: true,
        },
    }
}

#[test]
fn a_refusal_before_anything_ran_carries_its_code_and_message() {
    let refusal = CloneFinalDto::error_of(IpcError::clone_busy());
    assert_eq!(
        serde_json::to_value(&refusal).unwrap(),
        serde_json::json!({
            "outcome": "error",
            "code": "clone_busy",
            "message": "Another clone into this destination is still running",
        })
    );
}

#[test]
fn every_ssh_failure_becomes_a_stable_code() {
    for (error, expected) in [
        (
            SshError::ToolMissing {
                tool: "ssh-keyscan".into(),
            },
            "clone_host_key_check_failed",
        ),
        (
            SshError::ToolFailed {
                tool: "ssh-keyscan".into(),
                code: Some(1),
                stderr: "xmalloc: out of memory".into(),
            },
            "clone_host_key_check_failed",
        ),
        (
            SshError::Io {
                kind: std::io::ErrorKind::BrokenPipe,
                message: "Broken pipe".into(),
            },
            "clone_host_key_check_failed",
        ),
        // The host could not be reached: the network, not the tools, is what to
        // check, so it carries the network code and not the host-key one.
        (
            SshError::Timeout {
                tool: "ssh-keyscan".into(),
                after: std::time::Duration::from_secs(15),
            },
            "clone_network_unreachable",
        ),
        (
            SshError::Unreachable {
                detail: "Connection refused".into(),
            },
            "clone_network_unreachable",
        ),
        (
            SshError::ChangedKey {
                host: "git.example.invalid".into(),
                port: 2222,
                key_type: "ssh-ed25519".into(),
            },
            "clone_host_key_changed",
        ),
        (
            SshError::FingerprintMismatch {
                accepted: "SHA256:accepted".into(),
                presented: vec!["SHA256:presented".into()],
            },
            "clone_host_key_fingerprint_mismatch",
        ),
        (SshError::NoKnownHostsFile, "clone_host_key_write_failed"),
        (
            SshError::KnownHostsWrite {
                path: PathBuf::from("/home/user/.ssh/known_hosts"),
                kind: std::io::ErrorKind::PermissionDenied,
                message: "Permission denied".into(),
            },
            "clone_host_key_write_failed",
        ),
        (
            SshError::InvalidUrl {
                url: "ssh://".into(),
                reason: "the host is empty".into(),
            },
            "invalid_clone_plan",
        ),
        (
            SshError::NotApplicable {
                url: "https://git.example.invalid/owner/repo.git".into(),
            },
            "invalid_clone_plan",
        ),
    ] {
        assert_eq!(IpcError::from(error.clone()).code, expected, "{error:?}");
        assert!(!IpcError::from(error).message.is_empty());
    }
}

#[test]
fn a_source_or_host_the_ssh_module_rejects_is_a_plan_git_cannot_run() {
    // The clone dialog's own copy for a plan it cannot run: what to check is the
    // source, not this environment's tools (`T7`).
    let invalid = IpcError::from(SshError::InvalidUrl {
        url: "ssh://".into(),
        reason: "the host is empty".into(),
    });
    assert_eq!(invalid.code, "invalid_clone_plan");
    assert_eq!(
        invalid.message,
        "Invalid SSH URL \"ssh://\": the host is empty"
    );
    let not_ssh = IpcError::from(SshError::NotApplicable {
        url: "https://git.example.invalid/owner/repo.git".into(),
    });
    assert_eq!(not_ssh.code, "invalid_clone_plan");
    assert_eq!(
        not_ssh.message,
        "Not an SSH URL: https://git.example.invalid/owner/repo.git"
    );
}

#[test]
fn a_host_the_environment_could_not_reach_says_so_and_keeps_the_network_hint() {
    let timeout = IpcError::from(SshError::Timeout {
        tool: "ssh-keyscan".into(),
        after: std::time::Duration::from_secs(15),
    });
    assert_eq!(timeout.code, "clone_network_unreachable");
    assert_eq!(timeout.message, "ssh-keyscan timed out after 15s");
    let unreachable = IpcError::from(SshError::Unreachable {
        detail: "Connection refused".into(),
    });
    assert_eq!(unreachable.code, "clone_network_unreachable");
    assert_eq!(
        unreachable.message,
        "No host key was presented: Connection refused"
    );
    // A tool that is missing or failed is a check that could not be made, and says
    // which tool in its own words.
    let missing = IpcError::from(SshError::ToolMissing {
        tool: "ssh-keyscan".into(),
    });
    assert_eq!(missing.code, "clone_host_key_check_failed");
    assert_eq!(missing.message, "OpenSSH tool not found: ssh-keyscan");
    let failed = IpcError::from(SshError::ToolFailed {
        tool: "ssh-keyscan".into(),
        code: Some(1),
        stderr: "xmalloc: out of memory".into(),
    });
    assert_eq!(failed.code, "clone_host_key_check_failed");
    assert_eq!(
        failed.message,
        "ssh-keyscan exited with code 1: xmalloc: out of memory"
    );
}

#[test]
fn a_clone_that_could_not_be_attempted_keeps_the_code_of_what_went_wrong() {
    let plan_refusal: IpcError = CloneError::Plan(ClonePlanError::EmptySource).into();
    assert_eq!(plan_refusal.code, "invalid_clone_plan");
    let destination: IpcError = CloneError::Destination {
        path: PathBuf::from("/home/user/dev/repo"),
        kind: std::io::ErrorKind::PermissionDenied,
        message: "Permission denied".into(),
    }
    .into();
    assert_eq!(destination.code, "clone_failed");
    // A Git that is not installed says so, with the message the app already has.
    let missing: IpcError = CloneError::Git(GitError::GitNotFound {
        program: "git".into(),
    })
    .into();
    assert_eq!(missing.code, "git_missing");
}

#[test]
fn the_acceptance_answer_is_written_already_known_or_a_typed_refusal() {
    assert_eq!(
        AcceptHostKeyDto::of(Ok(Acceptance::AlreadyKnown)),
        AcceptHostKeyDto::AlreadyKnown
    );
    assert_eq!(
        serde_json::to_value(AcceptHostKeyDto::of(Ok(Acceptance::Written {
            path: PathBuf::from("/home/user/.ssh/known_hosts"),
        })))
        .unwrap(),
        serde_json::json!({
            "outcome": "written",
            "path": {
                "display": "/home/user/.ssh/known_hosts",
                "raw": "L2hvbWUvdXNlci8uc3NoL2tub3duX2hvc3Rz",
            },
        })
    );
    let refused = AcceptHostKeyDto::of(Err(SshError::FingerprintMismatch {
        accepted: "SHA256:accepted".into(),
        presented: vec!["SHA256:presented".into()],
    }));
    assert_eq!(
        serde_json::to_value(&refused).unwrap(),
        serde_json::json!({
            "outcome": "refused",
            "code": "clone_host_key_fingerprint_mismatch",
            "message": "The key presented now does not match the accepted fingerprint \
                        SHA256:accepted (presented: [\"SHA256:presented\"])",
        })
    );
    assert_eq!(
        AcceptHostKeyDto::of(Ok(Acceptance::AlreadyKnown)),
        AcceptHostKeyDto::AlreadyKnown
    );
    assert_eq!(
        serde_json::to_value(AcceptHostKeyDto::AlreadyKnown).unwrap(),
        serde_json::json!({ "outcome": "alreadyKnown" })
    );
}

#[test]
fn clone_events_are_tagged_camel_case_and_the_output_is_the_commits_own_stream() {
    let mut relay = CloneEventRelay::new();
    let chunk = |stream, text: &str| {
        CloneEvent::Output(OutputChunk {
            stream,
            bytes: text.as_bytes().to_vec(),
        })
    };
    let mut events = relay.event(chunk(OutputStream::Stdout, "Cloning into 'repo'...\n"));
    events.extend(relay.event(CloneEvent::Phase(PhaseUpdate {
        phase: ClonePhase::Receiving,
        percent: 42,
        items: Some((42, 100)),
    })));
    events.extend(relay.event(CloneEvent::Phase(PhaseUpdate {
        phase: ClonePhase::ResolvingDeltas,
        percent: 0,
        items: None,
    })));
    events.extend(relay.event(chunk(OutputStream::Stderr, "done\n")));
    events.extend(relay.finish());
    assert_eq!(
        serde_json::to_value(&events).unwrap(),
        serde_json::json!([
            { "event": "output", "seq": 0, "stream": "stdout", "text": "Cloning into 'repo'...\n" },
            {
                "event": "phase",
                "phase": "receiving",
                "percent": 42,
                "done": 42,
                "total": 100,
            },
            { "event": "phase", "phase": "resolvingDeltas", "percent": 0 },
            { "event": "output", "seq": 1, "stream": "stderr", "text": "done\n" },
        ])
    );
    let capped = CloneEventDto::from(StreamedOutputDto::OutputCapped { limit_bytes: 40 });
    assert_eq!(
        serde_json::to_value(capped).unwrap(),
        serde_json::json!({ "event": "outputCapped", "limitBytes": 40 })
    );
    for phase in [
        ClonePhase::Counting,
        ClonePhase::Compressing,
        ClonePhase::Receiving,
        ClonePhase::ResolvingDeltas,
        ClonePhase::UpdatingFiles,
    ] {
        let value = serde_json::to_value(ClonePhaseDto::from(phase)).unwrap();
        assert!(value.is_string(), "{value}");
    }
}

#[test]
fn a_finished_event_is_the_only_terminal_one_and_carries_the_result() {
    let finished = CloneEventDto::Finished {
        result: Box::new(CloneFinalDto::error_of(IpcError::clone_busy())),
    };
    assert_eq!(
        serde_json::to_value(&finished).unwrap()["event"],
        "finished"
    );
    assert!(matches!(finished, CloneEventDto::Finished { .. }));
}

#[test]
fn the_started_answer_names_the_operation_the_cancel_uses() {
    assert_eq!(
        serde_json::to_value(CloneStartedDto {
            operation_id: "op1".into(),
        })
        .unwrap(),
        serde_json::json!({ "operationId": "op1" })
    );
}

#[test]
fn the_agent_reports_a_clone_git_finished_as_the_destination_it_wrote() {
    // The agent runs inside one environment and opens no repository (D5): its answer
    // names the destination, and the app opens the repository it wrote.
    let mut finished = outcome(CloneStatus::Cloned);
    finished.disk = DestinationAfter::Cloned;
    let run = CloneRunDto::of_outcome(&finished, EnvironmentDto::Native);
    assert_eq!(
        serde_json::to_value(&run).unwrap(),
        serde_json::json!({
            "outcome": "cloned",
            "plan": plan(),
            "destination": {
                "display": "/home/user/dev/repo",
                "raw": base64::encode(b"/home/user/dev/repo"),
            },
            "disk": { "state": "cloned" },
        })
    );
    // The IPC answer is the app's own: its spelling of the inputs and the tab it
    // opened, which is why the arm above is never an IPC answer.
    let app_inputs = CloneInputsDto {
        plan: ClonePlanDto {
            parent: r"\\wsl.localhost\Debian\home\user\dev".into(),
            ..plan()
        },
        destination: PathDto::of_path(Path::new("/home/user/dev/repo")),
        disk: DestinationAfterDto::Cloned,
    };
    assert!(matches!(
        CloneFinalDto::of_run(run, EnvironmentDto::Native, app_inputs.clone()),
        CloneFinalDto::Error { ref code, .. } if code == "internal_error"
    ));

    // Every other outcome is the same answer as the native route, with the app's inputs.
    let changed = outcome(CloneStatus::HostKeyChanged {
        report: report(HostKeyState::Changed),
    });
    let app = CloneFinalDto::of_run(
        CloneRunDto::of_outcome(&changed, EnvironmentDto::Native),
        EnvironmentDto::Wsl {
            distro: "Debian".into(),
        },
        app_inputs.clone(),
    );
    let CloneFinalDto::HostKeyChanged { report } = &app else {
        panic!("not a changed key: {app:?}");
    };
    // The report names the environment the app asked, not the agent's own.
    assert_eq!(
        report.environment,
        EnvironmentDto::Wsl {
            distro: "Debian".into()
        }
    );
    let failed = outcome(CloneStatus::Failed {
        failure: CloneFailure::Network,
        code: Some(128),
    });
    let app = CloneFinalDto::of_run(
        CloneRunDto::of_outcome(&failed, EnvironmentDto::Native),
        EnvironmentDto::Native,
        app_inputs.clone(),
    );
    let CloneFinalDto::Failed { code, inputs, .. } = &app else {
        panic!("not a failure: {app:?}");
    };
    assert_eq!(code, "clone_network_unreachable");
    assert_eq!(inputs, &app_inputs);
    let cancelled = outcome(CloneStatus::Cancelled);
    assert!(matches!(
        CloneFinalDto::of_run(
            CloneRunDto::of_outcome(&cancelled, EnvironmentDto::Native),
            EnvironmentDto::Native,
            app_inputs.clone(),
        ),
        CloneFinalDto::Cancelled { inputs } if inputs == app_inputs
    ));
    // A refusal outside Git keeps its stable code.
    let refused = CloneRunDto::error_of(IpcError::clone_busy());
    assert!(matches!(
        CloneFinalDto::of_run(refused, EnvironmentDto::Native, app_inputs),
        CloneFinalDto::Error { ref code, .. } if code == "clone_busy"
    ));
}

#[test]
fn the_clone_notification_names_its_operation_and_never_carries_the_terminal_event() {
    let params = CloneEventNotificationDto {
        operation_id: "op1".into(),
        event: CloneEventDto::Phase {
            phase: ClonePhaseDto::Receiving,
            percent: 42,
            done: Some(42),
            total: Some(100),
        },
    };
    assert_eq!(CLONE_EVENT_METHOD, "clone/event");
    assert_eq!(
        serde_json::to_value(&params).unwrap(),
        serde_json::json!({
            "operationId": "op1",
            "event": "phase",
            "phase": "receiving",
            "percent": 42,
            "done": 42,
            "total": 100,
        })
    );
}

#[test]
fn a_path_state_tells_a_file_from_a_missing_folder() {
    for (state, name) in [
        (PathStateDto::Directory, "directory"),
        (PathStateDto::File, "file"),
        (PathStateDto::Missing, "missing"),
    ] {
        assert_eq!(
            serde_json::to_value(state).unwrap(),
            serde_json::json!(name)
        );
    }
}

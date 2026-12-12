#![allow(clippy::unwrap_used)]

use evolgit_core::{
    CommitEvent, CommitReport, CommitResult, CoreError, HeadChange, HeadSnapshot, SnapshotDrift,
};
use evolgit_git::{
    path::GitPath, status::BranchHead, CommitMode, OutputChunk, OutputStream, PlanError,
    RetainedOutput, Signing,
};
use serde_json::json;

use super::*;
use crate::input::{MAX_COMMIT_MESSAGE_BYTES, MAX_CO_AUTHORS, MAX_CO_AUTHOR_BYTES};

fn plan() -> CommitPlanDto {
    CommitPlanDto {
        message: "Subject\n\nBody\n".into(),
        mode: CommitModeDto::New,
        reset_author: false,
        skip_hooks: false,
        sign_off: false,
        signing: SigningDto::FollowConfig,
        allow_empty: false,
        co_authors: vec![],
    }
}

fn code(result: Result<evolgit_git::CommitPlan, crate::error::IpcError>) -> String {
    let error = result.unwrap_err();
    assert!(!error.message.is_empty());
    error.code
}

#[test]
fn a_plan_dto_becomes_the_typed_plan_with_every_option() {
    let dto = CommitPlanDto {
        message: "Reword me".into(),
        mode: CommitModeDto::Reword,
        reset_author: true,
        skip_hooks: true,
        sign_off: true,
        signing: SigningDto::NoSign,
        allow_empty: true,
        co_authors: vec!["Example Usér <user@example.invalid>".into()],
    };
    let typed = dto.to_plan().unwrap();
    assert_eq!(typed.message, "Reword me");
    assert_eq!(typed.mode, CommitMode::Reword);
    assert!(typed.reset_author && typed.skip_hooks && typed.sign_off && typed.allow_empty);
    assert_eq!(typed.signing, Signing::NoSign);
    assert_eq!(typed.co_authors.len(), 1);
    assert_eq!(typed.co_authors[0].name, "Example Usér");
    assert_eq!(typed.co_authors[0].email, "user@example.invalid");

    let amend = CommitPlanDto {
        mode: CommitModeDto::Amend,
        signing: SigningDto::Sign,
        ..plan()
    };
    let typed = amend.to_plan().unwrap();
    assert_eq!(
        (typed.mode, typed.signing),
        (CommitMode::Amend, Signing::Sign)
    );
}

#[test]
fn the_plan_is_validated_again_at_the_boundary() {
    let invalid = |dto: CommitPlanDto| code(dto.to_plan());
    assert_eq!(
        invalid(CommitPlanDto {
            message: "  \n".into(),
            ..plan()
        }),
        "invalid_commit_plan"
    );
    assert_eq!(
        invalid(CommitPlanDto {
            message: "a\0b".into(),
            ..plan()
        }),
        "invalid_commit_plan"
    );
    // Resetting the author only applies when amending or rewording.
    assert_eq!(
        invalid(CommitPlanDto {
            reset_author: true,
            ..plan()
        }),
        "invalid_commit_plan"
    );
    for text in [
        "no brackets",
        "Name <>",
        "<a@b.c>",
        "Name <a b@c>",
        "A <b> <c@d>",
        "Line\nBreak <a@b.c>",
    ] {
        assert_eq!(
            invalid(CommitPlanDto {
                co_authors: vec![text.into()],
                ..plan()
            }),
            "invalid_commit_plan",
            "{text:?}"
        );
    }
}

#[test]
fn an_invalid_co_author_is_named_by_its_position() {
    let dto = CommitPlanDto {
        co_authors: vec!["Ok <ok@example.com>".into(), "broken".into()],
        ..plan()
    };
    let error = dto.to_plan().unwrap_err();
    assert_eq!(error.code, "invalid_commit_plan");
    assert_eq!(
        error.message,
        PlanError::InvalidCoAuthor { index: 1 }.to_string()
    );
}

#[test]
fn oversized_plans_are_refused_before_any_parsing() {
    let invalid = |dto: CommitPlanDto| code(dto.to_plan());
    let at_limit = CommitPlanDto {
        message: "a".repeat(MAX_COMMIT_MESSAGE_BYTES),
        ..plan()
    };
    assert!(at_limit.to_plan().is_ok());
    assert_eq!(
        invalid(CommitPlanDto {
            message: "a".repeat(MAX_COMMIT_MESSAGE_BYTES + 1),
            ..plan()
        }),
        "invalid_commit_plan"
    );
    assert_eq!(
        invalid(CommitPlanDto {
            co_authors: vec!["A <a@b.c>".into(); MAX_CO_AUTHORS + 1],
            ..plan()
        }),
        "invalid_commit_plan"
    );
    let long = format!("{} <a@b.c>", "n".repeat(MAX_CO_AUTHOR_BYTES));
    assert_eq!(
        invalid(CommitPlanDto {
            co_authors: vec![long],
            ..plan()
        }),
        "invalid_commit_plan"
    );
    assert!(CommitPlanDto {
        co_authors: vec!["A <a@b.c>".into(); MAX_CO_AUTHORS],
        ..plan()
    }
    .to_plan()
    .is_ok());
}

#[test]
fn the_plan_wire_shape_is_camel_case_and_strict() {
    let wire = json!({
        "message": "m", "mode": "amend", "resetAuthor": true, "skipHooks": false,
        "signOff": true, "signing": "followConfig", "allowEmpty": false,
        "coAuthors": ["A <a@b.c>"],
    });
    let dto: CommitPlanDto = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(dto.mode, CommitModeDto::Amend);
    assert_eq!(serde_json::to_value(&dto).unwrap(), wire);
    for bad in [
        json!({ "mode": "squash" }),
        json!({ "signing": "maybe" }),
        json!({ "extra": true }),
    ] {
        let mut value = wire.clone();
        value
            .as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        assert!(serde_json::from_value::<CommitPlanDto>(value).is_err());
    }
}

fn chunk(stream: OutputStream, bytes: &[u8]) -> OutputChunk {
    OutputChunk {
        stream,
        bytes: bytes.to_vec(),
    }
}

fn texts(events: &[CommitEventDto]) -> Vec<(u64, OutputStreamDto, String)> {
    events
        .iter()
        .map(|event| match event {
            CommitEventDto::Output { seq, stream, text } => (*seq, *stream, text.clone()),
            other => panic!("not an output event: {other:?}"),
        })
        .collect()
}

#[test]
fn output_chunks_keep_their_order_and_stream_tag() {
    let mut relay = OutputRelay::new();
    let mut events = Vec::new();
    events.extend(relay.push(chunk(OutputStream::Stdout, b"one\n")));
    events.extend(relay.push(chunk(OutputStream::Stderr, b"two\n")));
    events.extend(relay.push(chunk(OutputStream::Stdout, b"three\n")));
    events.extend(relay.finish());
    assert_eq!(
        texts(&events),
        [
            (0, OutputStreamDto::Stdout, "one\n".into()),
            (1, OutputStreamDto::Stderr, "two\n".into()),
            (2, OutputStreamDto::Stdout, "three\n".into()),
        ]
    );
}

#[test]
fn a_character_split_between_chunks_is_not_garbled() {
    let bytes = "héllo ✓".as_bytes();
    let mut relay = OutputRelay::new();
    let mut events = Vec::new();
    // Cut inside `é` and inside `✓`.
    for part in [&bytes[..2], &bytes[2..9], &bytes[9..]] {
        events.extend(relay.push(chunk(OutputStream::Stdout, part)));
    }
    events.extend(relay.finish());
    let joined: String = texts(&events)
        .into_iter()
        .map(|(_, _, text)| text)
        .collect();
    assert_eq!(joined, "héllo ✓");
    let seqs: Vec<u64> = texts(&events).iter().map(|(seq, ..)| *seq).collect();
    assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]), "{seqs:?}");
}

#[test]
fn each_stream_keeps_its_own_incomplete_character() {
    let mut relay = OutputRelay::new();
    let mut events = Vec::new();
    events.extend(relay.push(chunk(OutputStream::Stdout, &"é".as_bytes()[..1])));
    events.extend(relay.push(chunk(OutputStream::Stderr, b"err\n")));
    events.extend(relay.push(chunk(OutputStream::Stdout, &"é".as_bytes()[1..])));
    events.extend(relay.finish());
    let out: String = texts(&events)
        .into_iter()
        .filter(|(_, stream, _)| *stream == OutputStreamDto::Stdout)
        .map(|(_, _, text)| text)
        .collect();
    assert_eq!(out, "é");
}

#[test]
fn invalid_bytes_and_a_truncated_ending_become_replacement_characters() {
    let mut relay = OutputRelay::new();
    let mut events = relay.push(chunk(OutputStream::Stdout, b"a\xffb\xe2\x9c"));
    events.extend(relay.finish());
    let joined: String = texts(&events)
        .into_iter()
        .map(|(_, _, text)| text)
        .collect();
    assert_eq!(joined, "a\u{fffd}b\u{fffd}");
}

#[test]
fn streaming_stops_at_the_cap_and_says_so_once() {
    let mut relay = OutputRelay::with_cap(10);
    let mut events = relay.push(chunk(OutputStream::Stdout, b"0123456"));
    events.extend(relay.push(chunk(OutputStream::Stderr, b"789abc")));
    events.extend(relay.push(chunk(OutputStream::Stdout, b"more")));
    events.extend(relay.finish());
    let (output, rest): (Vec<_>, Vec<_>) = events
        .into_iter()
        .partition(|event| matches!(event, CommitEventDto::Output { .. }));
    let total: String = texts(&output)
        .into_iter()
        .map(|(_, _, text)| text)
        .collect();
    assert_eq!(total, "0123456789");
    assert_eq!(rest, [CommitEventDto::OutputCapped { limit_bytes: 10 }]);
    assert_eq!(MAX_STREAMED_OUTPUT_BYTES, 1024 * 1024);
}

fn head(oid: &str) -> Result<Option<String>, CoreError> {
    Ok(Some(oid.into()))
}

fn tail() -> RetainedOutput {
    RetainedOutput {
        stdout: b"out \xc3\xa9".to_vec(),
        stderr: b"hook said no\n".to_vec(),
        truncated: true,
    }
}

fn final_json(report: CommitReport) -> serde_json::Value {
    serde_json::to_value(CommitFinalDto::from_report(report)).unwrap()
}

#[test]
fn every_commit_result_has_its_own_final_shape() {
    let report = |result| CommitReport {
        result,
        output: tail(),
        index_changed: None,
        tree_check_failed: false,
    };
    assert_eq!(
        final_json(report(CommitResult::Committed {
            head: head("abc"),
            cancel_incomplete: true,
        })),
        json!({
            "outcome": "committed",
            "head": { "state": "commit", "oid": "abc" },
            "cancelIncomplete": true,
            "treeCheckFailed": false,
        })
    );
    // A HEAD that could not be read is not an unborn branch, and no result is dropped for it.
    assert_eq!(
        final_json(report(CommitResult::Committed {
            head: Err(CoreError::NotARepository),
            cancel_incomplete: false,
        })),
        json!({
            "outcome": "committed",
            "head": { "state": "unreadable" },
            "cancelIncomplete": false,
            "treeCheckFailed": false,
        })
    );
    assert_eq!(
        final_json(report(CommitResult::Failed { code: Some(1) })),
        json!({
            "outcome": "failed",
            "code": 1,
            "output": { "stdout": "out é", "stderr": "hook said no\n", "truncated": true },
        })
    );
    assert_eq!(
        final_json(report(CommitResult::Failed { code: None }))["code"],
        serde_json::Value::Null
    );
    assert_eq!(
        final_json(report(CommitResult::Cancelled {
            head: head("abc"),
            head_moved: Some(false),
        })),
        json!({
            "outcome": "cancelled",
            "head": { "state": "commit", "oid": "abc" },
            "headMoved": false,
        })
    );
    assert_eq!(
        final_json(report(CommitResult::CancelIncomplete {
            head: Ok(None),
            head_moved: None,
        })),
        json!({
            "outcome": "cancelIncomplete",
            "head": { "state": "unborn" },
        })
    );
    assert_eq!(
        final_json(report(CommitResult::RewordChangedTree {
            new_head: "def".into(),
        })),
        json!({ "outcome": "rewordChangedTree", "newHead": "def" })
    );
}

fn error_json(error: CoreError) -> serde_json::Value {
    serde_json::to_value(CommitFinalDto::from_error(error)).unwrap()
}

#[test]
fn refusals_before_the_write_keep_their_stable_code_and_detail() {
    let identity = error_json(CoreError::IdentityUnset {
        missing_name: true,
        missing_email: false,
    });
    assert_eq!(identity["outcome"], "error");
    assert_eq!(identity["code"], "identity_unset");
    assert!(identity["message"]
        .as_str()
        .unwrap()
        .contains("git config --global user.name"));

    let locked = error_json(CoreError::IndexLocked {
        lock_path: "/repo/.git/index.lock".into(),
    });
    assert_eq!(locked["code"], "index_locked");
    assert_eq!(locked["lockPath"], "/repo/.git/index.lock");

    let before = HeadSnapshot {
        head: BranchHead::Named("main".into()),
        oid: Some("aaa".into()),
    };
    let after = HeadSnapshot {
        head: BranchHead::Detached,
        oid: Some("bbb".into()),
    };
    let stale = error_json(CoreError::StaleSnapshot {
        drift: Box::new(SnapshotDrift {
            head: Some(HeadChange { before, after }),
            staged_added: vec![GitPath::from("new.txt")],
            staged_removed: vec![],
            staged_changed: vec![GitPath::from(b"odd-\xff".to_vec())],
        }),
    });
    assert_eq!(stale["code"], "stale_snapshot");
    assert_eq!(
        stale["drift"],
        json!({
            "head": {
                "before": { "head": { "kind": "named", "name": "main" }, "oid": "aaa" },
                "after": { "head": { "kind": "detached" }, "oid": "bbb" },
            },
            "stagedAdded": [{ "display": "new.txt", "raw": "bmV3LnR4dA==" }],
            "stagedRemoved": [],
            "stagedChanged": [{ "display": "odd-\u{fffd}", "raw": "b2RkLf8=" }],
        })
    );

    let plan = error_json(CoreError::InvalidCommitPlan(PlanError::EmptyMessage));
    assert_eq!(plan["code"], "invalid_commit_plan");
    let git = error_json(CoreError::GitFailed {
        code: Some(128),
        stderr: "fatal".into(),
    });
    assert_eq!(git["code"], "git_failed");
    assert!(git.get("lockPath").is_none() && git.get("drift").is_none());
}

#[test]
fn events_are_tagged_by_kind() {
    assert_eq!(
        serde_json::to_value(CommitEventDto::Output {
            seq: 3,
            stream: OutputStreamDto::Stderr,
            text: "x".into(),
        })
        .unwrap(),
        json!({ "event": "output", "seq": 3, "stream": "stderr", "text": "x" })
    );
    assert_eq!(
        serde_json::to_value(CommitEventDto::OutputCapped { limit_bytes: 5 }).unwrap(),
        json!({ "event": "outputCapped", "limitBytes": 5 })
    );
    let finished = CommitEventDto::Finished {
        result: CommitFinalDto::from_error(CoreError::NotARepository),
    };
    assert_eq!(serde_json::to_value(finished).unwrap()["event"], "finished");
}

#[test]
fn what_a_cancel_and_a_reword_left_behind_is_reported() {
    let report = |result, index_changed, tree_check_failed| CommitReport {
        result,
        output: RetainedOutput::default(),
        index_changed,
        tree_check_failed,
    };
    // A hook staged files before Cancel stopped it.
    assert_eq!(
        final_json(report(
            CommitResult::Cancelled {
                head: head("abc"),
                head_moved: Some(false),
            },
            Some(true),
            false,
        )),
        json!({
            "outcome": "cancelled",
            "head": { "state": "commit", "oid": "abc" },
            "headMoved": false,
            "indexChanged": true,
        })
    );
    assert_eq!(
        final_json(report(
            CommitResult::CancelIncomplete {
                head: head("abc"),
                head_moved: None,
            },
            Some(false),
            false,
        ))["indexChanged"],
        false
    );
    // A reword whose tree could not be compared afterwards.
    assert_eq!(
        final_json(report(
            CommitResult::Committed {
                head: head("abc"),
                cancel_incomplete: false,
            },
            None,
            true,
        ))["treeCheckFailed"],
        true
    );
}

#[test]
fn a_wait_for_the_index_lock_is_an_event_in_between_the_output() {
    let mut relay = OutputRelay::new();
    let waiting = relay.event(CommitEvent::WaitingForLock {
        attempt: 2,
        max: 5,
        path: "/repo/.git/index.lock".into(),
    });
    assert_eq!(
        serde_json::to_value(&waiting).unwrap(),
        json!([{ "event": "waitingForLock", "attempt": 2, "max": 5, "path": "/repo/.git/index.lock" }])
    );
    let output = relay.event(CommitEvent::Output(chunk(OutputStream::Stdout, b"hi\n")));
    assert_eq!(
        texts(&output),
        [(0, OutputStreamDto::Stdout, "hi\n".into())]
    );
}

fn emitted_bytes(events: &[CommitEventDto]) -> usize {
    events
        .iter()
        .map(|event| match event {
            CommitEventDto::Output { text, .. } => text.len(),
            _ => 0,
        })
        .sum()
}

#[test]
fn the_cap_counts_the_text_sent_not_the_bytes_read() {
    // Each invalid byte becomes a 3-byte replacement character: 4 bytes read, 12 sent.
    let mut relay = OutputRelay::with_cap(10);
    let mut events = relay.push(chunk(OutputStream::Stdout, &[0xff; 4]));
    events.extend(relay.push(chunk(OutputStream::Stdout, b"later")));
    events.extend(relay.finish());
    assert!(emitted_bytes(&events) <= 10, "{events:?}");
    let joined: String = events
        .iter()
        .filter_map(|event| match event {
            CommitEventDto::Output { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    // The cut falls on a character boundary: three whole replacement characters (9 bytes).
    assert_eq!(joined, "\u{fffd}".repeat(3));
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, CommitEventDto::OutputCapped { limit_bytes: 10 }))
            .count(),
        1
    );
}

#[test]
fn a_replacement_character_made_at_the_end_respects_the_cap_too() {
    // Eight bytes of text leave room for 2: the incomplete character held at the end
    // (3 bytes once flushed as U+FFFD) does not fit and is not sent.
    let mut relay = OutputRelay::with_cap(10);
    let mut events = relay.push(chunk(OutputStream::Stdout, b"12345678\xe2\x9c"));
    events.extend(relay.finish());
    assert!(emitted_bytes(&events) <= 10, "{events:?}");
    assert!(events
        .iter()
        .any(|event| matches!(event, CommitEventDto::OutputCapped { .. })));
}

#[test]
fn an_agent_notification_names_its_operation_and_flattens_the_event() {
    let notification = CommitEventNotificationDto {
        operation_id: "op7".into(),
        event: CommitEventDto::Output {
            seq: 0,
            stream: OutputStreamDto::Stdout,
            text: "hi\n".into(),
        },
    };
    let value = serde_json::to_value(&notification).unwrap();
    assert_eq!(
        value,
        json!({ "operationId": "op7", "event": "output", "seq": 0, "stream": "stdout", "text": "hi\n" })
    );
    assert_eq!(
        serde_json::from_value::<CommitEventNotificationDto>(value).unwrap(),
        notification
    );
    let waiting = json!({ "operationId": "op8", "event": "waitingForLock", "attempt": 1, "max": 5, "path": "/r/.git/index.lock" });
    let parsed: CommitEventNotificationDto = serde_json::from_value(waiting).unwrap();
    assert_eq!(parsed.operation_id, "op8");
    assert!(matches!(
        parsed.event,
        CommitEventDto::WaitingForLock {
            attempt: 1,
            max: 5,
            ..
        }
    ));
    assert_eq!(COMMIT_EVENT_METHOD, "commit/event");
}

#[test]
fn a_transport_error_is_a_final_error_with_its_own_code_and_message() {
    let result = CommitFinalDto::from_ipc_error(crate::error::IpcError::new(
        "agent_failed",
        "The EvolGit agent failed",
    ));
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        json!({ "outcome": "error", "code": "agent_failed", "message": "The EvolGit agent failed" })
    );
}

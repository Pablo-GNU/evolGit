//! The commit calls of `AgentClient` against fake launchers (`/bin/sh` scripts
//! passed as an argument, never executed directly) and against the real agent.
//! Linux proof only; NOT WSL proof.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{self, Command},
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use evolgit_agent_client::{AgentClient, AgentState, Launcher, RepositoryHandle};
use evolgit_wire::commit::{
    CommitEventDto, CommitFinalDto, CommitModeDto, CommitPlanDto, HeadDto, OutputStreamDto,
    SigningDto,
};
use serde_json::{json, Value};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("evolgit-t7c-{}-{nonce}-{sequence}", process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            assert!(std::thread::panicking(), "cleanup: {error}");
        }
    }
}

/// `rid LINE` extracts the request id, `oid LINE` the operation id, `reply ID
/// RESULT` answers, `event OP JSON` sends a `commit/event` notification,
/// `hello` answers the handshake.
const PRELUDE: &str = r#"
rid() { printf '%s' "$1" | sed 's/.*"id":\([0-9][0-9]*\).*/\1/'; }
oid() { printf '%s' "$1" | sed 's/.*"operationId":"\([^"]*\)".*/\1/'; }
reply() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
event() { printf '{"jsonrpc":"2.0","method":"commit/event","params":{"operationId":"%s",%s}}\n' "$1" "$2"; }
HELLO='{"agentVersion":"0.0.0","protocolVersion":4}'
hello() { read -r line; reply "$(rid "$line")" "$HELLO"; }
OUT='"event":"output","seq":%s,"stream":"stderr","text":"line %s\\n"'
CANCELLED='{"outcome":"cancelled","head":{"state":"commit","oid":"abc"},"headMoved":false,"indexChanged":false}'
COMMITTED='{"outcome":"committed","head":{"state":"commit","oid":"def"},"cancelIncomplete":false,"treeCheckFailed":false}'
"#;

fn fake(dir: &TempDir, body: &str, args: &[&Path]) -> Launcher {
    let script = dir.path("fake-launcher.sh");
    fs::write(&script, format!("{PRELUDE}{body}\n")).unwrap();
    let mut all = vec![script.into_os_string()];
    all.extend(args.iter().map(|arg| arg.as_os_str().to_owned()));
    Launcher::new("/bin/sh", all)
}

fn quick(launcher: Launcher) -> AgentClient {
    AgentClient::new(launcher)
        .with_timeouts(Duration::from_millis(400), Duration::from_millis(400))
        .with_backoff(Duration::from_millis(20), Duration::from_millis(100))
}

fn handle() -> RepositoryHandle {
    RepositoryHandle {
        id: "r1".into(),
        session: 1,
    }
}

fn plan() -> CommitPlanDto {
    CommitPlanDto {
        message: "Subject".into(),
        mode: CommitModeDto::New,
        reset_author: false,
        skip_hooks: false,
        sign_off: false,
        signing: SigningDto::FollowConfig,
        allow_empty: false,
        co_authors: vec![],
    }
}

fn started(client: &AgentClient, operation: &str) -> evolgit_agent_client::RunningCommit {
    // The handle names session 1: the agent must be up, as it is once a repository was opened.
    client.ensure_started().unwrap();
    client
        .start_commit(&handle(), "L3g=", &plan(), "token", operation)
        .unwrap()
}

fn texts(events: &[CommitEventDto]) -> Vec<String> {
    events
        .iter()
        .map(|event| match event {
            CommitEventDto::Output { text, .. } => text.clone(),
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

#[test]
fn notifications_reach_the_callback_in_order_before_the_final_outcome() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
op="$(oid "$line")"
for n in 0 1 2; do event "$op" "$(printf "$OUT" $n $n)"; done
event "$op" '"event":"waitingForLock","attempt":1,"max":5,"path":"/r/.git/index.lock"'
reply "$(rid "$line")" "$COMMITTED"
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let running = started(&client, "op1");
    let mut events = Vec::new();
    let result = client
        .wait_commit(running, |event| events.push(event))
        .unwrap();
    assert!(matches!(
        result,
        CommitFinalDto::Committed { head: HeadDto::Commit { ref oid }, .. } if oid == "def"
    ));
    assert_eq!(events.len(), 4);
    assert_eq!(texts(&events[..3]), ["line 0\n", "line 1\n", "line 2\n"]);
    assert!(matches!(
        events[3],
        CommitEventDto::WaitingForLock {
            attempt: 1,
            max: 5,
            ..
        }
    ));
    assert_eq!(client.state(), AgentState::Ready);
}

#[test]
fn the_request_names_the_operation_the_plan_and_the_agent_side_token() {
    let dir = TempDir::new();
    let seen = dir.path("seen");
    let launcher = fake(
        &dir,
        r#"hello
read -r line
printf '%s\n' "$line" > "$1"
reply "$(rid "$line")" "$COMMITTED"
read -r _"#,
        &[&seen],
    );
    let client = quick(launcher);
    let running = started(&client, "op-77");
    client.wait_commit(running, |_| {}).unwrap();
    let request: Value = serde_json::from_str(&fs::read_to_string(&seen).unwrap()).unwrap();
    assert_eq!(request["method"], "commit");
    assert_eq!(
        request["params"],
        json!({
            "repositoryId": "r1", "worktreePathRaw": "L3g=", "snapshotToken": "token",
            "operationId": "op-77", "plan": serde_json::to_value(plan()).unwrap(),
        })
    );
}

#[test]
fn a_burst_of_notifications_is_not_unsolicited_output_and_none_is_lost() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
op="$(oid "$line")"
n=0
while [ $n -lt 3000 ]; do event "$op" "$(printf "$OUT" $n $n)"; n=$((n + 1)); done
reply "$(rid "$line")" "$COMMITTED"
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    let running = started(&client, "op1");
    let mut seen = 0usize;
    // A slow consumer: the reader waits for it instead of dropping events or failing.
    let result = client
        .wait_commit(running, |event| {
            let CommitEventDto::Output { seq, .. } = event else {
                panic!("unexpected {event:?}");
            };
            assert_eq!(seq as usize, seen);
            seen += 1;
            if seen.is_multiple_of(500) {
                thread::sleep(Duration::from_millis(20));
            }
        })
        .unwrap();
    assert_eq!(seen, 3000);
    assert!(matches!(result, CommitFinalDto::Committed { .. }));
    assert_eq!(client.state(), AgentState::Ready);
}

#[test]
fn a_commit_has_no_overall_time_limit_but_the_other_calls_keep_theirs() {
    let dir = TempDir::new();
    // The commit answers after 1.2 s, three times the 400 ms request timeout.
    let launcher = fake(
        &dir,
        r#"hello
read -r line
case "$line" in
*'"method":"commit"'*) sleep 1.2; reply "$(rid "$line")" "$COMMITTED";;
esac
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    let began = Instant::now();
    let running = started(&client, "op1");
    let result = client.wait_commit(running, |_| {}).unwrap();
    assert!(began.elapsed() >= Duration::from_secs(1));
    assert!(matches!(result, CommitFinalDto::Committed { .. }));

    // The read calls of the editor do time out.
    let hung = TempDir::new();
    let launcher = fake(&hung, "hello\nread -r _\nread -r _", &[]);
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let error = client.commit_context(&handle(), "L3g=").unwrap_err();
    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("timed out"), "{}", error.message);
    assert_eq!(client.state(), AgentState::Dead);
}

#[test]
fn other_calls_and_cancel_are_answered_while_a_commit_is_pending() {
    let dir = TempDir::new();
    // The commit ends only when `cancel_commit` arrives; `list_worktrees` is answered meanwhile.
    let launcher = fake(
        &dir,
        r#"hello
read -r commit_line
op="$(oid "$commit_line")"
event "$op" "$(printf "$OUT" 0 0)"
while read -r line; do
  case "$line" in
  *'"method":"list_worktrees"'*) reply "$(rid "$line")" '[]';;
  *'"method":"cancel_commit"'*)
    printf '%s\n' "$line" > "$1"
    reply "$(rid "$line")" null
    reply "$(rid "$commit_line")" "$CANCELLED";;
  esac
done"#,
        &[&dir.path("cancel-request")],
    );
    let client = Arc::new(quick(launcher));
    let running = started(&client, "op-9");
    let waiter = {
        let client = Arc::clone(&client);
        thread::spawn(move || {
            let mut events = Vec::new();
            let result = client.wait_commit(running, |event| events.push(event));
            (result, events)
        })
    };
    // Not blocked behind the pending commit.
    assert!(client.list_worktrees(&handle()).unwrap().is_empty());
    assert_eq!(client.state(), AgentState::Ready);
    client.cancel_commit(&handle(), "op-9").unwrap();

    let (result, events) = waiter.join().unwrap();
    assert_eq!(texts(&events), ["line 0\n"]);
    assert!(matches!(
        result.unwrap(),
        CommitFinalDto::Cancelled {
            head_moved: Some(false),
            ..
        }
    ));
    let request: Value =
        serde_json::from_str(&fs::read_to_string(dir.path("cancel-request")).unwrap()).unwrap();
    assert_eq!(request["method"], "cancel_commit");
    assert_eq!(request["params"], json!({"operationId": "op-9"}));
}

#[test]
fn cancelling_a_commit_the_agent_does_not_know_is_unknown_operation_and_stale_sessions_too() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"No commit with this id is running","data":{"code":"unknown_operation"}}}\n' "$(rid "$line")"
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    assert_eq!(
        client.cancel_commit(&handle(), "gone").unwrap_err().code,
        "unknown_operation"
    );
    // A handle of an earlier session never reaches this process.
    let old = RepositoryHandle {
        id: "r1".into(),
        session: 7,
    };
    assert_eq!(
        client.cancel_commit(&old, "gone").unwrap_err().code,
        "unknown_operation"
    );
}

#[test]
fn the_session_dying_mid_commit_is_an_explicit_error_not_a_hang() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
event "$(oid "$line")" "$(printf "$OUT" 0 0)"
exit 0"#,
        &[],
    );
    let client = quick(launcher);
    let running = started(&client, "op1");
    let mut events = Vec::new();
    let began = Instant::now();
    let error = client
        .wait_commit(running, |event| events.push(event))
        .unwrap_err();
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_eq!(error.code, "agent_failed");
    assert!(
        error.message.contains("commit") && error.message.contains("unknown"),
        "{}",
        error.message
    );
    assert_eq!(texts(&events), ["line 0\n"]);
    assert_eq!(client.state(), AgentState::Dead);
    // The next call restarts the agent.
    thread::sleep(Duration::from_millis(150));
    client.ensure_started().unwrap();
}

#[test]
fn killing_the_session_from_another_call_ends_the_pending_commit() {
    let dir = TempDir::new();
    // The agent never answers `cancel_commit`, so that call times out and kills the session.
    let launcher = fake(
        &dir,
        r#"hello
read -r line
event "$(oid "$line")" "$(printf "$OUT" 0 0)"
while read -r _; do :; done"#,
        &[],
    );
    let client = Arc::new(quick(launcher));
    let running = started(&client, "op1");
    let waiter = {
        let client = Arc::clone(&client);
        thread::spawn(move || client.wait_commit(running, |_| {}))
    };
    let error = client.cancel_commit(&handle(), "op1").unwrap_err();
    assert_eq!(error.code, "agent_failed");
    let ended = waiter.join().unwrap().unwrap_err();
    assert_eq!(ended.code, "agent_failed");
}

#[test]
fn output_nobody_asked_for_is_still_a_protocol_violation() {
    let dir = TempDir::new();
    // Notifications for an operation that is not running, and one that already finished.
    let launcher = fake(
        &dir,
        r#"hello
read -r line
reply "$(rid "$line")" "$COMMITTED"
event "op1" "$(printf "$OUT" 9 9)"
while read -r _; do :; done"#,
        &[],
    );
    let client = quick(launcher);
    let running = started(&client, "op1");
    client.wait_commit(running, |_| {}).unwrap();
    thread::sleep(Duration::from_millis(200));
    let error = client.list_worktrees(&handle()).unwrap_err();
    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("unsolicited"), "{}", error.message);

    let other = TempDir::new();
    let launcher = fake(
        &other,
        r#"hello
read -r line
event "someone-else" "$(printf "$OUT" 0 0)"
while read -r _; do :; done"#,
        &[],
    );
    let client = quick(launcher);
    let running = started(&client, "op2");
    let error = client.wait_commit(running, |_| {}).unwrap_err();
    assert_eq!(error.code, "agent_failed");
}

#[test]
fn a_malformed_or_finished_notification_ends_the_session() {
    for body in [
        // `finished` is the response to `commit`, never a notification.
        r#"event "$op" '"event":"finished","result":{"outcome":"cancelled","head":{"state":"unborn"}}'"#,
        r#"event "$op" '"event":"nonsense"'"#,
    ] {
        let dir = TempDir::new();
        let launcher = fake(
            &dir,
            &format!(
                "hello\nread -r line\nop=\"$(oid \"$line\")\"\n{body}\nwhile read -r _; do :; done"
            ),
            &[],
        );
        let client = quick(launcher);
        let running = started(&client, "op1");
        let error = client.wait_commit(running, |_| {}).unwrap_err();
        assert_eq!(error.code, "agent_failed", "{body}");
        assert_eq!(client.state(), AgentState::Dead);
    }
}

#[test]
fn a_refusal_of_the_agent_is_the_error_of_the_commit_with_its_code() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"The staged changes were not reviewed","data":{"code":"stale_snapshot"}}}\n' "$(rid "$line")"
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    let running = started(&client, "op1");
    let error = client.wait_commit(running, |_| {}).unwrap_err();
    assert_eq!(error.code, "stale_snapshot");
    // The agent answered, so the process is fine.
    assert_eq!(client.state(), AgentState::Ready);
}

#[test]
fn an_operation_id_already_running_is_refused_without_touching_the_session() {
    let dir = TempDir::new();
    let launcher = fake(&dir, "hello\nwhile read -r _; do :; done", &[]);
    let client = quick(launcher);
    let _running = started(&client, "op1");
    let error = client
        .start_commit(&handle(), "L3g=", &plan(), "token", "op1")
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code, "internal_error");
    assert_eq!(client.state(), AgentState::Ready);
}

#[test]
fn a_commit_of_a_handle_from_an_earlier_session_never_reaches_the_agent() {
    let dir = TempDir::new();
    let launcher = fake(&dir, "hello\nwhile read -r _; do :; done", &[]);
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let old = RepositoryHandle {
        id: "r1".into(),
        session: 9,
    };
    let error = client
        .start_commit(&old, "L3g=", &plan(), "token", "op1")
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code, "unknown_repository");
}

/// Output events as the agent writes them, and with JSON whitespace the agent never
/// writes but that is valid: both count against the same backlog.
const PLAIN: &str = r#""event":"output","seq":%s,"stream":"stderr","text":"line %s\\n""#;
const SPACED: &str = r#""event" : "output" , "seq":%s,"stream":"stderr","text":"line %s\\n""#;

#[test]
fn a_consumer_that_falls_behind_never_blocks_cancel_and_the_gap_is_reported() {
    behind_the_consumer(PLAIN);
}

#[test]
fn the_backlog_limit_holds_for_output_events_spelled_with_whitespace() {
    behind_the_consumer(SPACED);
}

fn behind_the_consumer(spelling: &str) {
    let dir = TempDir::new();
    let emitted = dir.path("emitted");
    let launcher = fake(
        &dir,
        r#"hello
read -r commit_line
op="$(oid "$commit_line")"
n=0
while [ $n -lt 2000 ]; do event "$op" "$(printf "$2" $n $n)"; n=$((n + 1)); done
: > "$1"
while read -r line; do
  case "$line" in
  *'"method":"cancel_commit"'*) reply "$(rid "$line")" null; reply "$(rid "$commit_line")" "$CANCELLED";;
  esac
done"#,
        &[&emitted, Path::new(spelling)],
    );
    let client = Arc::new(quick(launcher));
    let running = started(&client, "op1");
    // Dropping `release`, also when an assertion fails, lets the consumer go.
    let (release, gate) = mpsc::channel::<()>();
    let waiter = {
        let client = Arc::clone(&client);
        thread::spawn(move || {
            let (mut seen, mut capped, mut first) = (0, false, true);
            let result = client.wait_commit(running, |event| {
                if std::mem::take(&mut first) {
                    let _ = gate.recv_timeout(Duration::from_secs(20));
                }
                seen += 1;
                capped |= matches!(event, CommitEventDto::OutputCapped { .. });
            });
            (result, seen, capped)
        })
    };
    for _ in 0..500 {
        if emitted.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(emitted.exists(), "the reader was blocked by the consumer");
    // The consumer has taken nothing yet and the cancel is acknowledged.
    client.cancel_commit(&handle(), "op1").unwrap();
    drop(release);
    let (result, seen, capped) = waiter.join().unwrap();
    assert!(matches!(result.unwrap(), CommitFinalDto::Cancelled { .. }));
    assert!(seen < 2000 && capped, "{seen} events, capped: {capped}");
}

#[test]
fn an_output_event_the_reader_did_not_count_never_unbalances_the_backlog() {
    let dir = TempDir::new();
    // One spaced event, taken by the consumer well before the plain ones arrive.
    let launcher = fake(
        &dir,
        r#"hello
read -r line
op="$(oid "$line")"
event "$op" "$(printf "$1" 0 0)"
sleep 0.4
for n in 1 2 3; do event "$op" "$(printf "$OUT" $n $n)"; done
reply "$(rid "$line")" "$COMMITTED"
read -r _"#,
        &[Path::new(SPACED)],
    );
    let client = quick(launcher);
    let running = started(&client, "op1");
    let mut events = Vec::new();
    client
        .wait_commit(running, |event| events.push(event))
        .unwrap();
    assert_eq!(texts(&events).len(), 4, "{events:?}");
}

#[test]
fn a_request_the_agent_would_refuse_as_too_long_is_refused_before_it_is_sent() {
    let dir = TempDir::new();
    let sent = dir.path("sent");
    let launcher = fake(
        &dir,
        "hello\nwhile read -r _; do echo x >> \"$1\"; done",
        &[&sent],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let big = CommitPlanDto {
        message: "x".repeat(1024 * 1024),
        ..plan()
    };
    let error = client
        .start_commit(&handle(), "L3g=", &big, "token", "op1")
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code, "invalid_commit_plan");
    thread::sleep(Duration::from_millis(100));
    assert!(!sent.exists(), "the request was sent");
}

/// Under 1 MiB as a message, over it once every quote is escaped in the request line.
fn quote_heavy_plan() -> CommitPlanDto {
    CommitPlanDto {
        message: "\"".repeat(716_809),
        ..plan()
    }
}

#[test]
fn an_oversized_preview_is_refused_and_leaves_the_session_and_a_running_commit_alone() {
    let dir = TempDir::new();
    let sent = dir.path("sent");
    // The commit ends when `list_worktrees` is answered; a preview line would be recorded.
    let launcher = fake(
        &dir,
        r#"hello
read -r commit_line
while read -r line; do
  case "$line" in
  *'"method":"commit_preview"'*) echo x >> "$1";;
  *'"method":"list_worktrees"'*) reply "$(rid "$line")" '[]'; reply "$(rid "$commit_line")" "$COMMITTED";;
  esac
done"#,
        &[&sent],
    );
    let client = quick(launcher);
    let running = started(&client, "op1");
    let error = client
        .commit_preview(&handle(), "L3g=", &quote_heavy_plan())
        .unwrap_err();
    assert_eq!(error.code, "invalid_commit_plan");
    assert!(!sent.exists(), "the request was sent");
    assert_eq!(client.state(), AgentState::Ready);
    // The same session still serves, and the commit running on it ends normally.
    assert!(client.list_worktrees(&handle()).unwrap().is_empty());
    let result = client.wait_commit(running, |_| {}).unwrap();
    assert!(matches!(result, CommitFinalDto::Committed { .. }));
}

#[test]
fn a_reply_with_the_wrong_id_ends_a_pending_commit_while_the_pipe_stays_open() {
    let dir = TempDir::new();
    // The pipe stays open for 5 s: a caller that only waits for the commit would sit here.
    let launcher = fake(
        &dir,
        "hello\nread -r line\nreply 9999 \"$COMMITTED\"\nsleep 5",
        &[],
    );
    let client = quick(launcher);
    let running = started(&client, "op1");
    let began = Instant::now();
    let error = client.wait_commit(running, |_| {}).unwrap_err();
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "{:?}",
        began.elapsed()
    );
    assert_eq!(error.code, "agent_failed");
    assert!(
        error.message.contains("matches no request"),
        "{}",
        error.message
    );
}

// ---- the real agent ----

fn agent_binary() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| {
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let output = Command::new(cargo)
                .args("build -p evolgit-agent --offline --message-format=json".split(' '))
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            let binary = stdout
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .filter(|message| message["target"]["name"] == "evolgit-agent")
                .find_map(|message| message["executable"].as_str().map(PathBuf::from));
            match binary {
                Some(binary) if output.status.success() => binary,
                _ => panic!(
                    "building evolgit-agent: {}",
                    String::from_utf8_lossy(&output.stderr)
                ),
            }
        })
        .clone()
}

fn git(cwd: &Path, args: &[&str]) {
    let mut command = Command::new("git");
    Command::env(&mut command, "GIT_CONFIG_NOSYSTEM", "1");
    Command::env(&mut command, "GIT_CONFIG_GLOBAL", "/dev/null");
    let output = command
        .arg("-C")
        .arg(cwd)
        .args([
            "-c",
            "user.name=Client Test",
            "-c",
            "user.email=client@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_real_agent_commits_streams_a_hook_and_is_cancelled_through_the_client() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new();
    let repo = dir.path("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "--template=", "-b", "main"]);
    fs::write(repo.join("tracked.txt"), "base\n").unwrap();
    git(&repo, &["add", "tracked.txt"]);
    git(&repo, &["commit", "-m", "base"]);
    fs::write(repo.join("staged.txt"), "staged\n").unwrap();
    git(&repo, &["add", "staged.txt"]);

    // A launcher script keeps the user's Git configuration out of the agent's Git.
    let agent = agent_binary();
    let launcher = fake(
        &dir,
        r#"export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
git config --global --get user.name >/dev/null 2>&1
exec "$1" --stdio"#,
        &[&agent],
    );
    let client = Arc::new(AgentClient::new(launcher));
    let opened = client.open_repository(repo.to_str().unwrap()).unwrap();
    let raw = opened.repository.root.raw.clone();

    let context = client.commit_context(&opened.handle, &raw).unwrap();
    assert_eq!(context.staged.counts.total, 1);
    let preview = client
        .commit_preview(&opened.handle, &raw, &plan())
        .unwrap();
    assert!(preview.command.starts_with("git "));
    let git_output = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(git_output(&["rev-list", "--count", "HEAD"]), "1\n");

    // Identity: the test repository has none configured here, so it depends on the
    // machine; give it one in the repository itself.
    git(&repo, &["config", "user.name", "Example User"]);
    git(&repo, &["config", "user.email", "user@example.invalid"]);
    let context = client.commit_context(&opened.handle, &raw).unwrap();
    let running = client
        .start_commit(
            &opened.handle,
            &raw,
            &plan(),
            &context.snapshot_token,
            "op-a",
        )
        .unwrap();
    let mut events = Vec::new();
    let result = client
        .wait_commit(running, |event| events.push(event))
        .unwrap();
    assert!(
        matches!(result, CommitFinalDto::Committed { .. }),
        "{result:?}"
    );
    assert!(events
        .iter()
        .all(|event| matches!(event, CommitEventDto::Output { .. })));
    assert_eq!(git_output(&["rev-list", "--count", "HEAD"]), "2\n");

    // A hook that runs until cancelled.
    let hook = repo.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    let staging = repo.join(".git/hooks/pre-commit.staging");
    fs::write(&staging, "#!/bin/sh\necho ready\nsleep 60\n").unwrap();
    fs::set_permissions(&staging, fs::Permissions::from_mode(0o755)).unwrap();
    fs::rename(&staging, &hook).unwrap();
    fs::write(repo.join("again.txt"), "again\n").unwrap();
    git(&repo, &["add", "again.txt"]);
    let context = client.commit_context(&opened.handle, &raw).unwrap();
    let running = client
        .start_commit(
            &opened.handle,
            &raw,
            &plan(),
            &context.snapshot_token,
            "op-b",
        )
        .unwrap();
    let waiter = {
        let client = Arc::clone(&client);
        thread::spawn(move || {
            let mut stderr = String::new();
            let result = client.wait_commit(running, |event| {
                if let CommitEventDto::Output {
                    stream: OutputStreamDto::Stderr,
                    text,
                    ..
                } = event
                {
                    stderr.push_str(&text);
                }
            });
            (result, stderr)
        })
    };
    // Cancel once the hook is running, which its first line proves.
    let began = Instant::now();
    let mut cancelled = false;
    while !cancelled && began.elapsed() < Duration::from_secs(20) {
        thread::sleep(Duration::from_millis(100));
        cancelled = client.cancel_commit(&opened.handle, "op-b").is_ok();
    }
    assert!(cancelled);
    let (result, _) = waiter.join().unwrap();
    assert!(
        matches!(
            result.unwrap(),
            CommitFinalDto::Cancelled {
                head_moved: Some(false),
                ..
            }
        ),
        "the hook was cancelled"
    );
    assert_eq!(git_output(&["rev-list", "--count", "HEAD"]), "2\n");
}

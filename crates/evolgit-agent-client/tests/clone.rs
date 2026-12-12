//! The clone methods of `AgentClient` against fake launchers (`/bin/sh` scripts
//! passed as an argument, never executed directly) and against the real agent.
//! Linux proof only; NOT WSL proof.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{self, Command},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use evolgit_agent_client::{AgentClient, AgentState, Launcher};
use evolgit_wire::{
    clone::{CloneEventDto, ClonePlanDto, CloneRunDto, DestinationAfterDto},
    dto::PathStateDto,
    error::IpcError,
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
            std::env::temp_dir().join(format!("evolgit-t8c-{}-{nonce}-{sequence}", process::id()));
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
/// RESULT` answers, `event OP JSON` sends a `clone/event` notification, `hello`
/// answers the handshake.
const PRELUDE: &str = r#"
rid() { printf '%s' "$1" | sed 's/.*"id":\([0-9][0-9]*\).*/\1/'; }
oid() { printf '%s' "$1" | sed 's/.*"operationId":"\([^"]*\)".*/\1/'; }
reply() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
event() { printf '{"jsonrpc":"2.0","method":"clone/event","params":{"operationId":"%s",%s}}\n' "$1" "$2"; }
HELLO='{"agentVersion":"0.0.0","protocolVersion":4}'
hello() { read -r line; reply "$(rid "$line")" "$HELLO"; }
PLAN='"plan":{"parent":"/home/u/dev","folder":"repo","url":"https://git.example.invalid/owner/repo.git"}'
DEST='"destination":{"display":"/home/u/dev/repo","raw":"L2hvbWUvdS9kZXYvcmVwbw=="}'
CANCELLED="{\"outcome\":\"cancelled\",$PLAN,$DEST,\"disk\":{\"state\":\"nothing\"}}"
CLONED="{\"outcome\":\"cloned\",$PLAN,$DEST,\"disk\":{\"state\":\"cloned\"}}"
OUT='"event":"output","seq":%s,"stream":"stderr","text":"line %s\\n"'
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

fn plan() -> ClonePlanDto {
    ClonePlanDto {
        parent: "/home/u/dev".into(),
        folder: "repo".into(),
        url: "https://git.example.invalid/owner/repo.git".into(),
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, IpcError>) -> String {
    result.unwrap_err().code
}

fn texts(events: &[CloneEventDto]) -> Vec<String> {
    events
        .iter()
        .map(|event| match event {
            CloneEventDto::Output { text, .. } => text.clone(),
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
for n in 0 1; do event "$op" "$(printf "$OUT" $n $n)"; done
event "$op" '"event":"phase","phase":"receiving","percent":42,"done":42,"total":100'
event "$op" '"event":"outputCapped","limitBytes":40'
reply "$(rid "$line")" "$CLONED"
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let running = client.start_clone(&plan(), "op1").unwrap();
    let mut events = Vec::new();
    let result = client
        .wait_clone(running, |event| events.push(event))
        .unwrap();
    assert!(matches!(
        result,
        CloneRunDto::Cloned { ref inputs }
            if inputs.disk == DestinationAfterDto::Cloned
                && inputs.plan.folder == "repo"
    ));
    assert_eq!(events.len(), 4);
    assert_eq!(texts(&events[..2]), ["line 0\n", "line 1\n"]);
    assert!(matches!(
        events[2],
        CloneEventDto::Phase {
            percent: 42,
            done: Some(42),
            total: Some(100),
            ..
        }
    ));
    assert!(matches!(
        events[3],
        CloneEventDto::OutputCapped { limit_bytes: 40 }
    ));
    assert_eq!(client.state(), AgentState::Ready);
}

#[test]
fn the_request_names_the_operation_and_the_plan_and_nothing_of_the_app() {
    let dir = TempDir::new();
    let seen = dir.path("seen");
    let launcher = fake(
        &dir,
        &format!(
            r#"hello
read -r line
printf '%s\n' "$line" > '{}'
reply "$(rid "$line")" "$CANCELLED"
read -r _"#,
            seen.display()
        ),
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let running = client.start_clone(&plan(), "clone-7").unwrap();
    client.wait_clone(running, |_| {}).unwrap();
    let request: Value = serde_json::from_str(&fs::read_to_string(&seen).unwrap()).unwrap();
    assert_eq!(request["method"], "clone");
    assert_eq!(
        request["params"],
        json!({"plan": plan(), "operationId": "clone-7"})
    );
}

#[test]
fn a_clone_has_no_overall_time_limit_while_the_other_calls_keep_theirs() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
op="$(oid "$line")"
sleep 1
event "$op" '"event":"phase","phase":"receiving","percent":100'
reply "$(rid "$line")" "$CLONED"
read -r _"#,
        &[],
    );
    // The request timeout is 400 ms; the clone runs longer and is waited for.
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let began = Instant::now();
    let running = client.start_clone(&plan(), "op1").unwrap();
    let result = client.wait_clone(running, |_| {}).unwrap();
    assert!(matches!(result, CloneRunDto::Cloned { .. }));
    assert!(began.elapsed() >= Duration::from_millis(900), "{began:?}");
    // An ordinary call still has the request timeout.
    let timed = Instant::now();
    assert_eq!(code(client.path_state("/home/u")), "agent_failed");
    let timed = timed.elapsed();
    assert!(timed < Duration::from_secs(2), "{timed:?}");
}

#[test]
fn other_calls_and_cancel_are_answered_while_a_clone_is_pending() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
clone="$(rid "$line")"
op="$(oid "$line")"
event "$op" '"event":"phase","phase":"receiving","percent":10'
read -r line
reply "$(rid "$line")" 'null'
event "$op" '"event":"phase","phase":"receiving","percent":20'
reply "$clone" "$CANCELLED"
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let running = client.start_clone(&plan(), "op1").unwrap();
    // The notification was delivered, so the clone is in flight; cancel answers
    // without waiting for it.
    let mut events = Vec::new();
    let cancelling = client.cancel_clone("op1");
    cancelling.unwrap();
    let result = client
        .wait_clone(running, |event| events.push(event))
        .unwrap();
    assert!(matches!(result, CloneRunDto::Cancelled { .. }));
    assert_eq!(events.len(), 2, "{events:?}");
}

#[test]
fn cancelling_a_clone_the_agent_does_not_know_is_unknown_operation() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"No clone with this id is running","data":{"code":"unknown_operation"}}}\n' "$(rid "$line")"
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    assert_eq!(code(client.cancel_clone("op9")), "unknown_operation");
}

#[test]
fn the_session_dying_mid_clone_is_an_explicit_error_that_names_the_destination() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
op="$(oid "$line")"
event "$op" '"event":"phase","phase":"receiving","percent":10'
exit 1"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let running = client.start_clone(&plan(), "op1").unwrap();
    let error = client.wait_clone(running, |_| {}).unwrap_err();
    assert_eq!(error.code, "agent_failed");
    assert!(
        error.message.contains("clone was running") && error.message.contains("destination"),
        "{}",
        error.message
    );
    assert_eq!(client.state(), AgentState::Dead);
}

#[test]
fn a_protocol_3_agent_is_a_mismatch_that_asks_for_a_reinstall() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"read -r line
reply "$(rid "$line")" '{"agentVersion":"0.0.0","protocolVersion":3}'
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    let error = client.start_clone(&plan(), "op1").err().unwrap();
    assert_eq!(error.code, "protocol_mismatch");
    assert!(
        error.message.contains("protocol version 3") && error.message.contains("version 4"),
        "{}",
        error.message
    );
}

#[test]
fn an_operation_id_already_running_is_refused_without_touching_the_session() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
clone="$(rid "$line")"
op="$(oid "$line")"
event "$op" '"event":"phase","phase":"receiving","percent":10'
read -r line
reply "$(rid "$line")" 'null'
reply "$clone" "$CANCELLED"
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let running = client.start_clone(&plan(), "op1").unwrap();
    assert_eq!(
        client.start_clone(&plan(), "op1").err().unwrap().code,
        "internal_error"
    );
    client.cancel_clone("op1").unwrap();
    assert!(matches!(
        client.wait_clone(running, |_| {}).unwrap(),
        CloneRunDto::Cancelled { .. }
    ));
    assert_eq!(client.state(), AgentState::Ready);
}

#[test]
fn a_commit_and_a_clone_with_the_same_operation_id_do_not_learn_each_others_events() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
clone="$(rid "$line")"
clone_op="$(oid "$line")"
read -r line
open="$(rid "$line")"
reply "$open" '{"id":"r1","root":{"display":"/home/u/dev","raw":"L2hvbWUvdS9kZXY="},"commonDir":{"display":"/home/u/dev/.git","raw":"L2hvbWUvdS9kZXYvLmdpdA=="},"kind":"normal","isLinkedWorktree":false,"location":{"kind":"native"},"environment":{"kind":"native"},"warnings":[],"git":{"version":"git version 2.47.3","supportsPathFormatAbsolute":true,"supportsWorktreeListZ":true}}'
read -r line
printf '{"jsonrpc":"2.0","method":"commit/event","params":{"operationId":"%s","event":"output","seq":0,"stream":"stderr","text":"hook\\n"}}\n' "$(oid "$line")"
event "$clone_op" '"event":"output","seq":0,"stream":"stderr","text":"git\n"'
reply "$(rid "$line")" '{"outcome":"cancelled","head":{"state":"commit","oid":"abc"},"headMoved":false,"indexChanged":false}'
reply "$clone" "$CANCELLED"
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let clone = client.start_clone(&plan(), "op1").unwrap();
    let commit = {
        let opened = client.open_repository("/home/u/dev").unwrap();
        assert_eq!(opened.repository.id, "r1");
        client
            .start_commit(
                &opened.handle,
                "L2hvbWUvdS9kZXY=",
                &commit_plan(),
                "token",
                "op1",
            )
            .unwrap()
    };
    let mut clone_events = Vec::new();
    let mut commit_events = Vec::new();
    let commit_result = client
        .wait_commit(commit, |event| commit_events.push(event))
        .unwrap();
    assert!(matches!(
        commit_result,
        evolgit_wire::commit::CommitFinalDto::Cancelled { .. }
    ));
    assert!(matches!(
        client
            .wait_clone(clone, |event| clone_events.push(event))
            .unwrap(),
        CloneRunDto::Cancelled { .. }
    ));
    assert_eq!(texts(&clone_events), ["git\n"]);
    assert_eq!(commit_events.len(), 1);
}

fn commit_plan() -> evolgit_wire::commit::CommitPlanDto {
    evolgit_wire::commit::CommitPlanDto {
        message: "Subject".into(),
        mode: evolgit_wire::commit::CommitModeDto::New,
        reset_author: false,
        skip_hooks: false,
        sign_off: false,
        signing: evolgit_wire::commit::SigningDto::FollowConfig,
        allow_empty: false,
        co_authors: vec![],
    }
}

#[test]
fn cancel_commit_and_cancel_clone_are_different_methods_of_the_agent() {
    let dir = TempDir::new();
    let log = dir.path("methods");
    let launcher = fake(
        &dir,
        &format!(
            r#"hello
read -r line
clone="$(rid "$line")"
printf 'clone:%s\n' "$(oid "$line")" >> '{log}'
read -r line
printf 'cancel:%s\n' "$(oid "$line")" >> '{log}'
printf '{{"jsonrpc":"2.0","id":%s,"result":null}}\n' "$(rid "$line")"
reply "$clone" "$CANCELLED"
read -r _"#,
            log = log.display()
        ),
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let running = client.start_clone(&plan(), "op1").unwrap();
    client.cancel_clone("op1").unwrap();
    client.wait_clone(running, |_| {}).unwrap();
    assert_eq!(
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["clone:op1", "cancel:op1"]
    );
}

#[test]
fn accepting_a_host_key_and_probing_a_path_round_trip() {
    let dir = TempDir::new();
    let seen = dir.path("seen");
    let launcher = fake(
        &dir,
        &format!(
            r#"hello
read -r line
printf '%s\n' "$line" >> '{seen}'
reply "$(rid "$line")" '{{"outcome":"written","path":{{"display":"/k","raw":"L2s="}}}}'
read -r line
printf '%s\n' "$line" >> '{seen}'
reply "$(rid "$line")" '"file"'
read -r line
printf '%s\n' "$line" >> '{seen}'
reply "$(rid "$line")" '"missing"'
read -r _"#,
            seen = seen.display()
        ),
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let accepted = client
        .accept_host_key(
            "git.example.invalid",
            2222,
            "ssh-ed25519",
            "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n",
        )
        .unwrap();
    let evolgit_wire::clone::AcceptHostKeyDto::Written { path } = accepted else {
        panic!("not written: {accepted:?}");
    };
    assert_eq!(path.display, "/k");
    assert_eq!(
        client.path_state("/home/u/repo").unwrap(),
        PathStateDto::File
    );
    assert_eq!(
        client.path_state("/home/u/gone").unwrap(),
        PathStateDto::Missing
    );
    let requests: Vec<Value> = fs::read_to_string(&seen)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(requests[0]["method"], "accept_host_key");
    assert_eq!(
        requests[0]["params"],
        json!({
            "host": "git.example.invalid",
            "port": 2222,
            "keyType": "ssh-ed25519",
            "fingerprintSha256": "SHA256:5cB3x1kQ9pR7sT2uV4wY6zA8bC0dE1fG2hI3jK4lM5n",
        })
    );
    assert_eq!(requests[1]["params"], json!({"path": "/home/u/repo"}));
}

#[test]
fn a_consumer_that_falls_behind_never_blocks_cancel_and_the_gap_is_reported() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
clone="$(rid "$line")"
op="$(oid "$line")"
n=0
while [ "$n" -lt 300 ]; do event "$op" "$(printf "$OUT" $n $n)"; n=$((n + 1)); done
read -r line
printf '{"jsonrpc":"2.0","id":%s,"result":null}\n' "$(rid "$line")"
reply "$clone" "$CANCELLED"
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let running = client.start_clone(&plan(), "op1").unwrap();
    // Give the reader time to fill the queue, then cancel from another thread.
    thread::sleep(Duration::from_millis(200));
    client.cancel_clone("op1").unwrap();
    let mut events = Vec::new();
    let result = client
        .wait_clone(running, |event| events.push(event))
        .unwrap();
    assert!(matches!(result, CloneRunDto::Cancelled { .. }));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, CloneEventDto::OutputCapped { .. })),
        "the gap was not reported: {} events",
        events.len()
    );
    assert_eq!(client.state(), AgentState::Ready);
}

#[test]
fn an_event_of_another_clone_or_the_terminal_one_ends_the_session() {
    for line in [
        r#""operationId":"other","event":"phase","phase":"receiving","percent":1"#,
        r#""operationId":"op1","event":"finished""#,
    ] {
        let dir = TempDir::new();
        let launcher = fake(
            &dir,
            &format!(
                r#"hello
read -r line
printf '{{"jsonrpc":"2.0","method":"clone/event","params":{{{line}}}}}\n'
read -r _"#
            ),
            &[],
        );
        let client = quick(launcher);
        client.ensure_started().unwrap();
        let running = client.start_clone(&plan(), "op1").unwrap();
        let error = client.wait_clone(running, |_| {}).unwrap_err();
        assert_eq!(error.code, "agent_failed", "{line}: {error:?}");
        assert_eq!(client.state(), AgentState::Dead, "{line}");
    }
}

/// The built agent of this test run, so that a change in the wire types is
/// exercised end to end.
fn agent_binary() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| {
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let mut command = Command::new(cargo);
            command.args("build -p evolgit-agent --offline --message-format=json".split(' '));
            let output = command.output().unwrap();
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
    for (name, _) in std::env::vars_os() {
        if name
            .to_ascii_uppercase()
            .as_encoded_bytes()
            .starts_with(b"GIT_")
        {
            Command::env_remove(&mut command, name);
        }
    }
    let output = command
        .arg("-C")
        .arg(cwd)
        .args([
            "-c",
            "user.name=Agent Test",
            "-c",
            "user.email=agent@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_real_agent_clones_through_the_client_and_stops_on_cancel() {
    let dir = TempDir::new();
    let source = dir.path("source");
    fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "--template=", "-b", "main"]);
    fs::write(source.join("tracked.txt"), "base\n").unwrap();
    git(&source, &["add", "tracked.txt"]);
    git(&source, &["commit", "-m", "base"]);
    let parent = dir.path("dest");
    fs::create_dir_all(&parent).unwrap();

    let client = AgentClient::new(Launcher::new(agent_binary(), ["--stdio"]))
        .with_timeouts(Duration::from_secs(10), Duration::from_secs(10));
    let plan = ClonePlanDto {
        parent: parent.to_string_lossy().into_owned(),
        folder: "cloned".into(),
        url: format!("file://{}", source.display()),
    };
    let running = client.start_clone(&plan, "clone-1").unwrap();
    let mut events = Vec::new();
    let result = client
        .wait_clone(running, |event| events.push(event))
        .unwrap();
    let CloneRunDto::Cloned { inputs } = &result else {
        panic!("not cloned: {result:?}");
    };
    assert_eq!(inputs.disk, DestinationAfterDto::Cloned);
    assert!(parent.join("cloned/.git").is_dir());
    let text: String = events
        .iter()
        .filter_map(|event| match event {
            CloneEventDto::Output { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(text.contains("Cloning into"), "{text}");

    // The agent's read probe answers for the same environment as the clone.
    assert_eq!(
        client.path_state(&source.to_string_lossy()).unwrap(),
        PathStateDto::Directory
    );

    // Stop a clone of a destination that is still free.
    let plan = ClonePlanDto {
        folder: "stopped".into(),
        ..plan
    };
    let running = client.start_clone(&plan, "clone-2").unwrap();
    let _ = client.cancel_clone("clone-2");
    let result = client.wait_clone(running, |_| {}).unwrap();
    assert!(
        matches!(
            result,
            CloneRunDto::Cancelled { .. } | CloneRunDto::Cloned { .. }
        ),
        "{result:?}"
    );
}

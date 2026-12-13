//! Round trips and failure modes of `AgentClient` against fake launchers.
//!
//! The launchers are `/bin/sh` scripts written by the tests into a temporary
//! directory; one of them `exec`s the REAL `evolgit-agent` binary. The scripts
//! are passed to `/bin/sh` as an argument and never executed directly, so the
//! ETXTBSY race of exec'ing a freshly written file (see
//! `evolgit-git/tests/runner_real_git.rs`) cannot happen.
//!
//! This is NOT WSL proof: no `wsl.exe`, no distribution, no Windows pipes. It
//! only proves the protocol, timeout, restart and error-mapping logic of the
//! client against a local process.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use evolgit_agent_client::{AgentClient, AgentState, Launcher, RepositoryHandle};
use evolgit_wire::{
    diff::{DiffContentDto, DiffSideDto},
    discard::{DiscardActionDto, DiscardScopeDto, DiscardSelectionDto},
    dto::{BranchHeadDto, GitDto},
    stage::{StageDirectionDto, StageEventDto, StageScopeDto},
};
use serde_json::{json, Value};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            env::temp_dir().join(format!("evolgit-t4c-{}-{nonce}-{sequence}", process::id()));
        fs::create_dir(&path).unwrap_or_else(|error| panic!("create {path:?}: {error}"));
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            assert!(
                std::thread::panicking(),
                "temporary directory cleanup: {error}"
            );
        }
    }
}

/// Shell helpers every fake script starts with: `rid LINE` extracts the
/// request id, `reply ID RESULT` answers it, `hello` answers the handshake.
const PRELUDE: &str = r#"
rid() { printf '%s' "$1" | sed 's/.*"id":\([0-9][0-9]*\).*/\1/'; }
reply() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
HELLO='{"agentVersion":"0.0.0","protocolVersion":5}'
hello() { read -r line; reply "$(rid "$line")" "$HELLO"; }
"#;

/// A fake launcher running `body` with `args` as `$1`, `$2`, ...
fn fake(dir: &TempDir, body: &str, args: &[&Path]) -> Launcher {
    let script = dir.path("fake-launcher.sh");
    fs::write(&script, format!("{PRELUDE}{body}\n")).unwrap();
    let mut all = vec![script.into_os_string()];
    all.extend(args.iter().map(|arg| arg.as_os_str().to_owned()));
    Launcher::new("/bin/sh", all)
}

/// A repository handle of the given agent session (the first one is 1).
fn h(id: &str, session: u64) -> RepositoryHandle {
    RepositoryHandle {
        id: id.into(),
        session,
    }
}

fn quick(launcher: Launcher) -> AgentClient {
    AgentClient::new(launcher)
        .with_timeouts(Duration::from_millis(400), Duration::from_millis(400))
        .with_backoff(Duration::from_millis(20), Duration::from_millis(100))
}

fn code<T: std::fmt::Debug>(result: Result<T, evolgit_wire::error::IpcError>) -> String {
    result.unwrap_err().code
}

fn wait_until_gone(pid_file: &Path) {
    let pid = fs::read_to_string(pid_file).unwrap();
    let proc = PathBuf::from(format!("/proc/{}", pid.trim()));
    // A zombie keeps its /proc entry until it is reaped.
    for _ in 0..100 {
        if !proc.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("process {} was not killed and reaped", pid.trim());
}

fn agent_binary() -> PathBuf {
    // Built through this test run's own cargo and target directory, once, so
    // that no earlier build decides the result.
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| {
            let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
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
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args([
            "-c",
            "user.name=Client Test",
            "-c",
            "user.email=client@example.invalid",
        ])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("LC_ALL", "C")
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
fn full_round_trip_against_the_real_agent() {
    let dir = TempDir::new();
    let repo = dir.path("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    fs::write(repo.join("tracked.txt"), "base\n").unwrap();
    git(&repo, &["add", "tracked.txt"]);
    git(&repo, &["commit", "-m", "base"]);
    fs::write(repo.join("new.txt"), "new\n").unwrap();
    let plain = dir.path("plain");
    fs::create_dir(&plain).unwrap();

    let agent = agent_binary();
    let launcher = fake(&dir, r#"exec "$1" --stdio"#, &[&agent]);
    let client = AgentClient::new(launcher);
    assert_eq!(client.state(), AgentState::Stopped);
    assert_eq!(client.git(), None, "nothing is known before the handshake");

    let opened = client.open_repository(repo.to_str().unwrap()).unwrap();
    assert_eq!(client.state(), AgentState::Ready);
    // The Git of `hello` is the one that opened the repository.
    let git = client
        .git()
        .expect("the real agent reports its Git in hello");
    assert!(git.version.starts_with("git version "));
    assert_eq!(git, opened.repository.git);
    assert_eq!(opened.repository.root.display, repo.to_str().unwrap());
    assert_eq!(opened.repository.kind, "normal");

    let trees = client.list_worktrees(&opened.handle).unwrap();
    assert_eq!(trees.len(), 1);
    assert_eq!(trees[0].kind, "main");
    assert!(trees[0].is_selected_root);

    let status = client
        .worktree_status(&opened.handle, &trees[0].path.raw)
        .unwrap();
    assert!(matches!(&status.branch.head, BranchHeadDto::Named { name } if name == "main"));
    assert_eq!(status.groups.untracked.len(), 1);
    assert_eq!(status.groups.untracked[0].display, "new.txt");
    let file = &status.groups.untracked[0];
    let detail = client
        .worktree_diff(
            &opened.handle,
            &trees[0].path.raw,
            DiffSideDto::Untracked,
            &file.raw,
            None,
        )
        .unwrap();
    assert_eq!(&detail.path, file);
    assert_eq!(detail.side, DiffSideDto::Untracked);
    assert_eq!(detail.original_path, None);
    assert_eq!(
        detail.content,
        DiffContentDto::Untracked {
            text: "new\n".into()
        }
    );

    let raw = &trees[0].path.raw;
    let context = client.commit_context(&opened.handle, raw).unwrap();
    let stage = || {
        client
            .start_stage(
                &opened.handle,
                raw,
                StageDirectionDto::Stage,
                &StageScopeDto::File {
                    path_raw: file.raw.clone(),
                },
                &context.snapshot_token,
                "stage-file",
            )
            .unwrap()
    };
    let mut attempts = Vec::new();
    let lock = repo.join(".git/index.lock");
    fs::write(&lock, b"other Git operation").unwrap();
    let before = fs::read(repo.join(".git/index")).unwrap();
    let error = client
        .wait_stage(stage(), |event| {
            let StageEventDto::WaitingForLock(event) = event else {
                panic!("a lock held before the write is not a write-time collision");
            };
            assert_eq!(event.path, lock.to_str().unwrap());
            attempts.push((event.attempt, event.max));
        })
        .unwrap_err();
    assert_eq!(error.code, "index_locked", "{}", error.message);
    assert_eq!(attempts, vec![(1, 5), (2, 5), (3, 5), (4, 5), (5, 5)]);
    assert_eq!(fs::read(&lock).unwrap(), b"other Git operation");
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), before);
    fs::remove_file(&lock).unwrap();
    let refreshed = client
        .wait_stage(stage(), |_| panic!("the lock is free"))
        .unwrap();
    assert_eq!(refreshed.groups.staged[0].path, *file);
    assert!(refreshed.groups.untracked.is_empty());
    assert_eq!(fs::read(repo.join("new.txt")).unwrap(), b"new\n");

    let selection = DiscardSelectionDto {
        scope: DiscardScopeDto::File {
            path_raw: file.raw.clone(),
        },
        delete_new_files: true,
    };
    let preview = client
        .worktree_discard_preview(&opened.handle, raw, &selection)
        .unwrap();
    assert_eq!(preview.steps[0].action, DiscardActionDto::DeleteStagedNew);
    assert_eq!(preview.steps[0].paths, std::slice::from_ref(file));
    let start = || {
        client
            .start_discard(
                &opened.handle,
                raw,
                &selection,
                &preview.review,
                "discard-file",
            )
            .unwrap()
    };
    fs::write(&lock, b"other Git operation").unwrap();
    let before = fs::read(repo.join(".git/index")).unwrap();
    let error = client
        .wait_discard(start(), |_| {
            panic!("the capability gate must not start a lock wait")
        })
        .unwrap_err();
    assert_eq!(error.code, "discard_unavailable");
    assert_eq!(error.message, preview.recovery_unavailable_reason);
    assert_eq!(fs::read(&lock).unwrap(), b"other Git operation");
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), before);
    assert_eq!(fs::read(repo.join("new.txt")).unwrap(), b"new\n");
    fs::remove_file(lock).unwrap();

    client.close_repository(&opened.handle).unwrap();
    // Core errors keep the slice 1 codes and do not take the process down.
    assert_eq!(
        code(client.list_worktrees(&opened.handle)),
        "unknown_repository"
    );
    assert_eq!(
        code(client.open_repository(plain.to_str().unwrap())),
        "not_a_repository"
    );
    assert_eq!(
        code(client.open_repository("relative/path")),
        "invalid_path"
    );
    assert_eq!(client.state(), AgentState::Ready);
}

#[test]
fn the_stage_client_distinguishes_waits_from_terminal_write_collisions() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
case "$line" in *'"method":"worktree_stage"'*) ;; *) exit 1 ;; esac
printf '%s\n' '{"jsonrpc":"2.0","method":"worktree_stage/event","params":{"operationId":"stage","attempt":1,"max":5,"path":"/repo/.git/index.lock"}}'
printf '%s\n' '{"jsonrpc":"2.0","method":"worktree_stage/event","params":{"operationId":"stage","event":"writeLocked","path":"/repo/.git/index.lock"}}'
printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"Index locked","data":{"code":"index_locked"}}}\n' "$(rid "$line")"
read -r _"#,
        &[],
    );
    let client = AgentClient::new(launcher);
    client.ensure_started().unwrap();
    let stage = client
        .start_stage(
            &h("r1", 1),
            "L3JlcG8=",
            StageDirectionDto::Stage,
            &StageScopeDto::All {},
            "snapshot",
            "stage",
        )
        .unwrap();
    let mut events = Vec::new();
    let error = client
        .wait_stage(stage, |event| {
            events.push(serde_json::to_value(event).unwrap())
        })
        .unwrap_err();
    assert_eq!(error.code, "index_locked");
    assert_eq!(error.message, "Index locked");
    assert_eq!(
        events,
        [
            json!({"attempt": 1, "max": 5, "path": "/repo/.git/index.lock"}),
            json!({"event": "writeLocked", "path": "/repo/.git/index.lock"}),
        ]
    );
    assert_eq!(client.state(), AgentState::Ready);
}

// The real agent must refuse to execute. Keep testing the client's event
// routing and result decoding without adding a switch to the packaged agent.
#[test]
fn discard_client_reports_lock_events_and_partial_results() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
read -r line
case "$line" in *'"method":"worktree_discard"'*) ;; *) exit 1 ;; esac
printf '%s\n' '{"jsonrpc":"2.0","method":"worktree_discard/event","params":{"operationId":"discard-file","attempt":1,"max":5,"path":"/repo/.git/index.lock"}}'
reply "$(rid "$line")" '{"effects":[{"path":{"raw":"YQ==","display":"a"},"indexChanged":true,"worktreeChanged":true}],"unattemptedPaths":[{"raw":"Yg==","display":"b"}],"failure":{"action":"deleteUntracked","code":"index_locked","message":"Index locked"}}'
read -r _"#,
        &[],
    );
    let client = AgentClient::new(launcher);
    client.ensure_started().unwrap();
    let ticket = client
        .start_discard(
            &h("r1", 1),
            "L3JlcG8=",
            &DiscardSelectionDto {
                scope: DiscardScopeDto::All {},
                delete_new_files: true,
            },
            "review",
            "discard-file",
        )
        .unwrap();
    let mut attempts = Vec::new();
    let result = client
        .wait_discard(ticket, |event| {
            assert_eq!(event.path, "/repo/.git/index.lock");
            attempts.push((event.attempt, event.max));
        })
        .unwrap();
    assert_eq!(attempts, [(1, 5)]);
    assert_eq!(result.effects.len(), 1);
    assert_eq!(result.effects[0].path.raw, "YQ==");
    assert_eq!(result.effects[0].index_changed, Some(true));
    assert_eq!(result.effects[0].worktree_changed, Some(true));
    assert_eq!(result.unattempted_paths.len(), 1);
    assert_eq!(result.unattempted_paths[0].raw, "Yg==");
    let failure = result.failure.unwrap();
    assert_eq!(failure.action, DiscardActionDto::DeleteUntracked);
    assert_eq!(failure.code, "index_locked");
    assert_eq!(failure.message, "Index locked");
}

const GIT_HELLO: &str = r#"{"agentVersion":"0.0.0","protocolVersion":5,"git":{"version":"git version 2.47.3","supportsPathFormatAbsolute":true,"supportsWorktreeListZ":true}}"#;

#[test]
fn the_git_of_hello_is_kept_from_the_latest_handshake() {
    let dir = TempDir::new();
    let marker = dir.path("started-once");
    // The first agent reports Git; the one that replaces it is older and does not.
    let launcher = fake(
        &dir,
        r#"read -r line
if [ -e "$1" ]; then
  reply "$(rid "$line")" '{"agentVersion":"0.0.1","protocolVersion":5}'
else
  : > "$1"
  reply "$(rid "$line")" "$2"
  read -r _
  exit 0
fi
read -r _"#,
        &[&marker, Path::new(GIT_HELLO)],
    );
    let client = quick(launcher);
    assert_eq!(client.git(), None);
    client.ensure_started().unwrap();
    assert_eq!(
        client.git(),
        Some(GitDto {
            version: "git version 2.47.3".into(),
            supports_path_format_absolute: true,
            supports_worktree_list_z: true,
        })
    );
    assert_eq!(client.agent_version().as_deref(), Some("0.0.0"));
    assert_eq!(code(client.list_worktrees(&h("r1", 1))), "agent_failed");
    thread::sleep(Duration::from_millis(150));
    client.ensure_started().unwrap();
    assert_eq!(client.agent_version().as_deref(), Some("0.0.1"));
    assert_eq!(client.git(), None, "the older agent's hello has no git");
}

#[test]
fn a_snapshot_reads_state_git_version_and_error_of_one_agent() {
    let dir = TempDir::new();
    let marker = dir.path("started-once");
    // The first agent reports Git and dies on its first request; the one that
    // replaces it is older and does not report Git.
    let launcher = fake(
        &dir,
        r#"read -r line
if [ -e "$1" ]; then
  reply "$(rid "$line")" '{"agentVersion":"0.0.1","protocolVersion":5}'
else
  : > "$1"
  reply "$(rid "$line")" "$2"
  read -r _
  exit 0
fi
read -r _"#,
        &[&marker, Path::new(GIT_HELLO)],
    );
    let client = quick(launcher);
    let before = client.snapshot();
    assert_eq!(before.state, AgentState::Stopped);
    assert_eq!((before.git, before.agent_version), (None, None));
    assert!(before.last_error.is_none());

    client.ensure_started().unwrap();
    let first = client.snapshot();
    assert_eq!(first.state, AgentState::Ready);
    assert_eq!(first.agent_version.as_deref(), Some("0.0.0"));
    assert_eq!(first.git.unwrap().version, "git version 2.47.3");

    assert_eq!(code(client.list_worktrees(&h("r1", 1))), "agent_failed");
    assert_eq!(client.snapshot().state, AgentState::Dead);
    thread::sleep(Duration::from_millis(150));
    client.ensure_started().unwrap();
    let second = client.snapshot();
    assert_eq!(second.state, AgentState::Ready);
    assert_eq!(second.agent_version.as_deref(), Some("0.0.1"));
    assert_eq!(second.git, None, "the older agent's hello has no git");
}

#[test]
fn a_git_in_hello_that_is_not_a_git_dto_is_absent_and_does_not_fail_the_handshake() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"read -r line
reply "$(rid "$line")" '{"agentVersion":"0.0.0","protocolVersion":5,"git":"2.47.3"}'
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    assert_eq!(client.state(), AgentState::Ready);
    assert_eq!(client.git(), None);
}

#[test]
fn requests_use_increasing_ids_and_the_agent_parameter_names() {
    let dir = TempDir::new();
    let log = dir.path("requests.log");
    let launcher = fake(
        &dir,
        r#"while read -r line; do
  printf '%s\n' "$line" >> "$1"
  id=$(rid "$line")
  case "$line" in
    *'"hello"'*) reply "$id" "$HELLO";;
    *close_repository*) reply "$id" null;;
    *) reply "$id" '[]';;
  esac
done"#,
        &[&log],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    assert!(client.list_worktrees(&h("r1", 1)).unwrap().is_empty());
    assert!(client.list_worktrees(&h("r2", 1)).unwrap().is_empty());
    client.close_repository(&h("r1", 1)).unwrap();

    let requests: Vec<Value> = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let ids: Vec<_> = requests
        .iter()
        .map(|request| request["id"].clone())
        .collect();
    assert_eq!(ids, [json!(1), json!(2), json!(3), json!(4)]);
    let methods: Vec<_> = requests
        .iter()
        .map(|request| request["method"].clone())
        .collect();
    assert_eq!(
        methods,
        [
            "hello",
            "list_worktrees",
            "list_worktrees",
            "close_repository"
        ]
        .map(Value::from)
    );
    assert!(requests.iter().all(|request| request["jsonrpc"] == "2.0"));
    assert!(requests[0].get("params").is_none());
    assert_eq!(requests[1]["params"], json!({"repositoryId": "r1"}));
    assert_eq!(requests[3]["params"], json!({"repositoryId": "r1"}));
}

#[test]
fn status_params_carry_the_raw_path() {
    let dir = TempDir::new();
    let log = dir.path("requests.log");
    let launcher = fake(
        &dir,
        r#"hello
read -r line
printf '%s\n' "$line" >> "$1"
read -r _"#,
        &[&log],
    );
    // The fake never answers the status request: it times out, which is fine here.
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let _ = client.worktree_status(&h("r1", 1), "L3g=");
    let request: Value = serde_json::from_str(fs::read_to_string(&log).unwrap().trim()).unwrap();
    assert_eq!(request["method"], "worktree_status");
    assert_eq!(
        request["params"],
        json!({"repositoryId": "r1", "worktreePathRaw": "L3g="})
    );
}

#[test]
fn a_missing_launcher_is_wsl_unavailable() {
    let client = quick(Launcher::new(
        "/nonexistent/evolgit-fake-wsl",
        ["--version"],
    ));
    assert_eq!(code(client.open_repository("/x")), "wsl_unavailable");
    assert_eq!(client.state(), AgentState::Dead);
}

#[test]
fn wsl_not_installed_on_stderr_is_wsl_unavailable() {
    let dir = TempDir::new();
    // Text unverified on a real machine; only a hint.
    let launcher = fake(
        &dir,
        "echo \"The Windows Subsystem for Linux is not installed. You can install by running 'wsl.exe --install'.\" >&2\nexit 1",
        &[],
    );
    assert_eq!(code(quick(launcher).ensure_started()), "wsl_unavailable");
}

#[test]
fn an_unknown_distribution_is_distro_not_found() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        "echo 'There is no distribution with the supplied name.' >&2\nexit 1",
        &[],
    );
    let client = quick(launcher);
    let error = client.ensure_started().unwrap_err();
    assert_eq!(error.code, "distro_not_found");
    assert!(
        error.message.contains("no distribution"),
        "{}",
        error.message
    );
    assert_eq!(client.state(), AgentState::Dead);
}

#[test]
fn a_missing_agent_file_is_agent_not_installed() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        "echo 'execvpe(/home/u/.local/share/evolgit/agent/0.0.0/evolgit-agent) failed: No such file or directory' >&2\nexit 1",
        &[],
    );
    assert_eq!(
        code(quick(launcher).ensure_started()),
        "agent_not_installed"
    );
}

#[test]
fn an_unexplained_exit_before_hello_is_agent_failed_with_stderr() {
    let dir = TempDir::new();
    let launcher = fake(&dir, "echo boom >&2\nexit 3", &[]);
    let client = quick(launcher);
    let error = client.ensure_started().unwrap_err();
    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("boom"), "{}", error.message);
    assert!(client.stderr_tail().contains("boom"));
    assert_eq!(client.state(), AgentState::Dead);
}

#[test]
fn an_agent_of_protocol_2_is_a_mismatch_that_asks_for_a_reinstall() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"read -r line
reply "$(rid "$line")" '{"agentVersion":"9.9.9","protocolVersion":2}'
read -r _"#,
        &[],
    );
    let client = quick(launcher);
    let error = client.ensure_started().unwrap_err();
    assert_eq!(error.code, "protocol_mismatch");
    assert!(
        error.message.contains("version 2") && error.message.contains("needs version 5"),
        "{}",
        error.message
    );
    assert_eq!(client.state(), AgentState::Dead);
}

#[test]
fn a_hang_after_the_handshake_times_out_and_the_process_is_reaped() {
    let dir = TempDir::new();
    let pid = dir.path("pid");
    let launcher = fake(
        &dir,
        "echo $$ > \"$1\"\nhello\nread -r _\nexec sleep 60",
        &[&pid],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let started = Instant::now();
    let error = client.list_worktrees(&h("r1", 1)).unwrap_err();
    assert!(
        started.elapsed() < Duration::from_millis(400 + 1000),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("timed out"), "{}", error.message);
    assert_eq!(client.state(), AgentState::Dead);
    wait_until_gone(&pid);
}

#[test]
fn a_hang_during_the_handshake_times_out_and_the_process_is_reaped() {
    let dir = TempDir::new();
    let pid = dir.path("pid");
    let launcher = fake(&dir, "echo $$ > \"$1\"\nexec sleep 60", &[&pid]);
    let client = quick(launcher);
    let started = Instant::now();
    let error = client.ensure_started().unwrap_err();
    assert!(
        started.elapsed() < Duration::from_millis(400 + 1000),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(error.code, "agent_failed");
    assert_eq!(client.state(), AgentState::Dead);
    wait_until_gone(&pid);
}

#[test]
fn a_garbage_line_is_agent_failed_and_kills_the_agent() {
    let dir = TempDir::new();
    let pid = dir.path("pid");
    let launcher = fake(
        &dir,
        "echo $$ > \"$1\"\nhello\nread -r _\necho 'this is not json'\nread -r _",
        &[&pid],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    assert_eq!(code(client.list_worktrees(&h("r1", 1))), "agent_failed");
    assert_eq!(client.state(), AgentState::Dead);
    wait_until_gone(&pid);
}

#[test]
fn a_result_that_is_not_the_expected_type_is_agent_failed() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        "hello\nread -r line\nreply \"$(rid \"$line\")\" '{\"not\":\"a list\"}'\nread -r _",
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    assert_eq!(code(client.list_worktrees(&h("r1", 1))), "agent_failed");
    assert_eq!(client.state(), AgentState::Dead);
}

#[test]
fn a_response_with_the_wrong_id_is_agent_failed() {
    let dir = TempDir::new();
    let launcher = fake(&dir, "hello\nread -r _\nreply 99 '[]'\nread -r _", &[]);
    let client = quick(launcher);
    client.ensure_started().unwrap();
    let error = client.list_worktrees(&h("r1", 1)).unwrap_err();
    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("id"), "{}", error.message);
    assert_eq!(client.state(), AgentState::Dead);
}

#[test]
fn rpc_protocol_errors_are_agent_failed_but_keep_the_process() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
while read -r line; do
  printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32602,"message":"bad params"}}\n' "$(rid "$line")"
done"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    for _ in 0..2 {
        let error = client.list_worktrees(&h("r1", 1)).unwrap_err();
        assert_eq!(error.code, "agent_failed");
        assert!(error.message.contains("bad params"), "{}", error.message);
        assert_eq!(client.state(), AgentState::Ready);
    }
}

#[test]
fn a_response_too_large_error_fails_only_that_request_and_keeps_the_session() {
    let dir = TempDir::new();
    // What the real agent answers for a reply over its line limit: a core-shaped
    // error for that request, then it serves on.
    let launcher = fake(
        &dir,
        r#"hello
while read -r line; do
  case "$line" in
    *'"r1"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"The response is larger than the 33554432 byte limit of one line","data":{"code":"response_too_large"}}}\n' "$(rid "$line")" ;;
    *) reply "$(rid "$line")" '[]' ;;
  esac
done"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    for _ in 0..2 {
        let error = client.worktree_status(&h("r1", 1), "L3g=").unwrap_err();
        assert_eq!(error.code, "response_too_large");
        assert!(error.message.contains("larger than"), "{}", error.message);
        assert_eq!(client.state(), AgentState::Ready);
        // Another handle of the same session still works.
        assert!(client.list_worktrees(&h("r2", 1)).unwrap().is_empty());
        assert_eq!(client.state(), AgentState::Ready);
    }
    assert_eq!(client.snapshot().last_error, None);
}

#[test]
fn a_line_over_the_limit_from_a_misbehaving_agent_is_still_a_protocol_violation() {
    let dir = TempDir::new();
    let pid = dir.path("pid");
    // 32 MiB + 16 bytes of one unterminated-looking line: the client must stop
    // reading at its limit, not buffer it.
    let launcher = fake(
        &dir,
        "echo $$ > \"$1\"\nhello\nread -r _\nhead -c 33554448 /dev/zero | tr '\\0' 'x'\necho\nread -r _",
        &[&pid],
    );
    let client =
        AgentClient::new(launcher).with_timeouts(Duration::from_secs(10), Duration::from_secs(10));
    client.ensure_started().unwrap();
    let error = client.list_worktrees(&h("r1", 1)).unwrap_err();
    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("larger than"), "{}", error.message);
    assert_eq!(client.state(), AgentState::Dead);
    wait_until_gone(&pid);
}

#[test]
fn eof_mid_session_then_the_next_call_restarts_the_agent() {
    let dir = TempDir::new();
    let marker = dir.path("started-once");
    let launcher = fake(
        &dir,
        r#"if [ -e "$1" ]; then second=1; else : > "$1"; fi
hello
read -r line
if [ -n "$second" ]; then reply "$(rid "$line")" '[]'; read -r _; else exit 0; fi"#,
        &[&marker],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    assert_eq!(code(client.list_worktrees(&h("r1", 1))), "agent_failed");
    assert_eq!(client.state(), AgentState::Dead);
    thread::sleep(Duration::from_millis(150));
    client.ensure_started().unwrap();
    assert!(client.list_worktrees(&h("r1", 2)).unwrap().is_empty());
    assert_eq!(client.state(), AgentState::Ready);
}

#[test]
fn calls_during_the_backoff_fail_fast_without_spawning() {
    let dir = TempDir::new();
    let starts = dir.path("starts");
    let launcher = fake(&dir, "echo started >> \"$1\"\nexit 3", &[&starts]);
    let client = AgentClient::new(launcher)
        .with_timeouts(Duration::from_secs(5), Duration::from_secs(5))
        .with_backoff(Duration::from_secs(10), Duration::from_secs(10));
    assert_eq!(code(client.ensure_started()), "agent_failed");
    let started = Instant::now();
    let error = client.ensure_started().unwrap_err();
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("backing off"), "{}", error.message);
    assert_eq!(fs::read_to_string(&starts).unwrap().lines().count(), 1);
}

#[test]
fn dropping_the_client_stops_the_agent() {
    let dir = TempDir::new();
    let pid = dir.path("pid");
    let launcher = fake(&dir, "echo $$ > \"$1\"\nhello\nread -r _", &[&pid]);
    let client = quick(launcher);
    client.ensure_started().unwrap();
    drop(client);
    wait_until_gone(&pid);
}

#[test]
fn a_flood_of_unsolicited_output_is_a_protocol_violation_and_is_not_buffered() {
    let dir = TempDir::new();
    let drained = dir.path("drained");
    // 100000 lines of ~40 bytes: the pipe alone cannot hold them, so the
    // marker only appears if the client keeps reading and buffering them.
    let launcher = fake(
        &dir,
        r#"hello
yes '{"jsonrpc":"2.0","method":"noise"}' | head -n 100000
: > "$1"
read -r _"#,
        &[&drained],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    thread::sleep(Duration::from_millis(700));
    assert!(!drained.exists(), "the client buffered unsolicited output");
    let error = client.list_worktrees(&h("r1", 1)).unwrap_err();
    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("unsolicited"), "{}", error.message);
    assert_eq!(client.state(), AgentState::Dead);
}

#[test]
fn a_single_unsolicited_line_is_not_taken_for_the_next_answer() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        r#"hello
echo '{"jsonrpc":"2.0","method":"noise"}'
while read -r line; do reply "$(rid "$line")" '[]'; done"#,
        &[],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    thread::sleep(Duration::from_millis(200));
    let error = client.list_worktrees(&h("r1", 1)).unwrap_err();
    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("unsolicited"), "{}", error.message);
}

#[test]
fn backing_off_reports_the_last_failure_not_a_generic_one() {
    let dir = TempDir::new();
    let launcher = fake(
        &dir,
        "echo 'There is no distribution with the supplied name.' >&2\nexit 1",
        &[],
    );
    let client = AgentClient::new(launcher)
        .with_timeouts(Duration::from_secs(5), Duration::from_secs(5))
        .with_backoff(Duration::from_secs(10), Duration::from_secs(10));
    assert_eq!(code(client.ensure_started()), "distro_not_found");
    let error = client.ensure_started().unwrap_err();
    assert_eq!(error.code, "distro_not_found");
    assert!(
        error.message.contains("no distribution"),
        "{}",
        error.message
    );
    assert!(error.message.contains("backing off"), "{}", error.message);
}

#[test]
fn late_stderr_of_a_dead_process_does_not_explain_the_next_start() {
    let dir = TempDir::new();
    let marker = dir.path("started-once");
    // First process: answers hello, dies on the next request, and leaves a
    // background job that writes the "no distribution" text to the same
    // stderr pipe after the second start began. Second process: silent exit.
    let launcher = fake(
        &dir,
        r#"if [ -e "$1" ]; then sleep 0.6; exit 3; fi
: > "$1"
hello
(exec </dev/null >/dev/null; sleep 0.5; echo 'There is no distribution with the supplied name.' >&2) &
read -r _
exit 0"#,
        &[&marker],
    );
    let client = AgentClient::new(launcher)
        .with_timeouts(Duration::from_secs(3), Duration::from_secs(3))
        .with_backoff(Duration::from_millis(20), Duration::from_millis(100));
    client.ensure_started().unwrap();
    assert_eq!(code(client.list_worktrees(&h("r1", 1))), "agent_failed");
    thread::sleep(Duration::from_millis(60));
    let error = client.ensure_started().unwrap_err();
    assert_eq!(error.code, "agent_failed", "{}", error.message);
    assert!(
        !client.stderr_tail().contains("no distribution"),
        "{}",
        client.stderr_tail()
    );
}

#[test]
fn an_agent_that_exits_while_idle_is_replaced_at_once_not_reported_ready() {
    let dir = TempDir::new();
    let starts = dir.path("starts");
    // The first process answers hello and exits; the second stays.
    let launcher = fake(
        &dir,
        "echo s >> \"$1\"\nhello\nif [ \"$(wc -l < \"$1\")\" -ge 2 ]; then read -r _; fi",
        &[&starts],
    );
    let client = quick(launcher);
    client.ensure_started().unwrap();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(client.state(), AgentState::Dead);
    // A repository of the dead process is gone, and asking does not restart.
    assert_eq!(
        code(client.list_worktrees(&h("r1", 1))),
        "unknown_repository"
    );
    client.ensure_started().unwrap();
    assert_eq!(fs::read_to_string(&starts).unwrap().lines().count(), 2);
    assert_eq!(client.state(), AgentState::Ready);
    assert_eq!(
        code(client.list_worktrees(&h("r1", 1))),
        "unknown_repository"
    );
}

/// Creates the file a gated fake agent waits for when dropped, so that a
/// failing test never leaves the agent (or a scoped thread) waiting.
struct Release<'a>(&'a Path);

impl Release<'_> {
    fn now(&self) {
        fs::write(self.0, "").unwrap();
    }
}

impl Drop for Release<'_> {
    fn drop(&mut self) {
        let _ = fs::write(self.0, "");
    }
}

/// T4 R4-003: the deadline of a request is end to end, and the wait for the
/// client counts against it. The client is held by a start whose handshake
/// reply is gated (start timeout 5 s); a request queued behind it fails after
/// the request timeout (400 ms) while the gate is still closed, so the wait for
/// the client is itself bounded and does not depend on the scheduler.
#[test]
fn the_wait_for_another_request_counts_against_the_request_timeout() {
    let dir = TempDir::new();
    let received = dir.path("received");
    let gate = dir.path("gate");
    // The fake acknowledges the hello, then waits (at most 10 s) for the gate.
    let launcher = fake(
        &dir,
        "read -r line\n: > \"$1\"\nn=0\nwhile [ ! -e \"$2\" ] && [ \"$n\" -lt 100 ]; do sleep 0.1; n=$((n + 1)); done\n\
         reply \"$(rid \"$line\")\" \"$HELLO\"\nwhile read -r line; do reply \"$(rid \"$line\")\" '[]'; done",
        &[&received, &gate],
    );
    let client = AgentClient::new(launcher)
        .with_timeouts(Duration::from_millis(400), Duration::from_secs(5))
        .with_backoff(Duration::from_millis(20), Duration::from_millis(100));

    thread::scope(|scope| {
        let release = Release(&gate);
        let starting = scope.spawn(|| client.ensure_started());
        // The start is in flight and holds the client.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !received.exists() {
            assert!(Instant::now() < deadline, "the fake agent never got hello");
            thread::sleep(Duration::from_millis(10));
        }

        let error = client.list_worktrees(&h("r1", 1)).unwrap_err();
        assert!(
            !gate.exists(),
            "the request failed only after the gate opened"
        );
        assert_eq!(error.code, "agent_failed");
        assert!(error.message.contains("timed out"), "{}", error.message);

        release.now();
        starting.join().unwrap().unwrap();
    });
    assert_eq!(client.state(), AgentState::Ready);
}

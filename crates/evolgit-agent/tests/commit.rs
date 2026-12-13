//! End-to-end: the built agent serves the commit operations over its stdio
//! protocol against disposable repositories made with real Git, with hooks that
//! are `/bin/sh` scripts. Linux proof only; NOT WSL proof.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{self, Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{json, Value};

const AGENT: &str = env!("CARGO_BIN_EXE_evolgit-agent");
const WAIT: Duration = Duration::from_secs(30);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "evolgit-t7-agent-{}-{nonce}-{sequence}",
            process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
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

/// Git with the user's and the system's configuration out of the way.
fn isolate(command: &mut Command) {
    for (name, _) in std::env::vars_os() {
        if name
            .to_ascii_uppercase()
            .as_encoded_bytes()
            .starts_with(b"GIT_")
        {
            Command::env_remove(command, name);
        }
    }
    for (name, value) in [
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("LC_ALL", "C"),
    ] {
        Command::env(command, name, value);
    }
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    isolate(&mut command);
    let output = command.arg("-C").arg(cwd).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// Writes an executable `/bin/sh` script that is safe to run at once while other
/// tests fork (write a staging file, rename it, run it until exec stops failing
/// with ETXTBSY; nothing opens it for writing afterwards).
fn write_executable(path: &Path, body: &str) {
    let mut staging = path.as_os_str().to_owned();
    staging.push(".staging");
    let staging = PathBuf::from(staging);
    let script = format!("#!/bin/sh\n[ -z \"$EVOLGIT_WARMUP\" ] || exit 0\n{body}\n");
    fs::write(&staging, script).unwrap();
    fs::set_permissions(&staging, fs::Permissions::from_mode(0o755)).unwrap();
    fs::rename(&staging, path).unwrap();
    for _ in 0..400 {
        let mut command = Command::new(path);
        Command::env(&mut command, "EVOLGIT_WARMUP", "1");
        match command.status() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                thread::sleep(Duration::from_millis(25));
            }
            Ok(_) => return,
            Err(error) => panic!("run {path:?}: {error}"),
        }
    }
    panic!("{path:?} is still busy for writing after 10 s");
}

struct Repo {
    _temp: TempDir,
    dir: PathBuf,
}

impl Repo {
    /// One commit, an identity (unless `identity` is false) and `staged.txt` staged.
    fn new(identity: bool) -> Self {
        let temp = TempDir::new();
        let dir = temp.0.join("repo");
        git(&temp.0, &["init", "--template=", "-b", "main", "repo"]);
        if identity {
            git(&dir, &["config", "user.name", "Example User"]);
            git(&dir, &["config", "user.email", "user@example.invalid"]);
        }
        fs::write(dir.join("tracked.txt"), "base\n").unwrap();
        git(&dir, &["add", "tracked.txt"]);
        git(
            &dir,
            &[
                "-c",
                "user.name=Seed",
                "-c",
                "user.email=seed@example.com",
                "commit",
                "-m",
                "base",
            ],
        );
        let repo = Self { _temp: temp, dir };
        repo.stage("staged.txt", "staged\n");
        repo
    }

    fn stage(&self, name: &str, content: &str) {
        fs::write(self.dir.join(name), content).unwrap();
        git(&self.dir, &["add", name]);
    }

    fn hook(&self, name: &str, body: &str) {
        let hooks = self.dir.join(".git/hooks");
        fs::create_dir_all(&hooks).unwrap();
        write_executable(&hooks.join(name), body);
    }

    fn head(&self) -> String {
        git(&self.dir, &["rev-parse", "HEAD"]).trim().into()
    }
}

/// The agent process, with a thread that turns each line of its output into a message.
struct Agent {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<Value>,
    next_id: i64,
}

impl Agent {
    fn spawn() -> Self {
        let mut command = Command::new(AGENT);
        isolate(&mut command);
        let mut child = command
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in stdout.lines() {
                let value: Value = serde_json::from_str(&line.unwrap()).unwrap();
                if sender.send(value).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
            next_id: 1,
        }
    }

    /// Sends a request and returns its id without waiting.
    fn send(&mut self, method: &str, params: Value) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
        id
    }

    fn next(&self) -> Value {
        self.lines
            .recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("the agent sent nothing"))
    }

    /// Everything up to and including the response to `id`: the notifications
    /// (as their params) and the response.
    fn until_response(&self, id: i64) -> (Vec<Value>, Value) {
        let mut events = Vec::new();
        loop {
            let message = self.next();
            if message.get("id") == Some(&json!(id)) {
                return (events, message);
            }
            assert_eq!(message["method"], "commit/event", "{message}");
            assert!(message.get("id").is_none());
            events.push(message["params"].clone());
        }
    }

    fn result(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        let (events, mut response) = self.until_response(id);
        assert!(events.is_empty());
        assert!(response.get("error").is_none(), "{method}: {response}");
        response["result"].take()
    }

    fn error(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        let (_, mut response) = self.until_response(id);
        assert!(response.get("result").is_none(), "{method}: {response}");
        response["error"].take()
    }

    fn open(&mut self, repo: &Repo) -> (String, String) {
        let opened = self.result(
            "open_repository",
            json!({"path": repo.dir.to_str().unwrap()}),
        );
        (
            opened["id"].as_str().unwrap().into(),
            opened["root"]["raw"].as_str().unwrap().into(),
        )
    }

    fn context(&mut self, id: &str, raw: &str) -> Value {
        self.result(
            "commit_context",
            json!({"repositoryId": id, "worktreePathRaw": raw}),
        )
    }

    fn token(&mut self, id: &str, raw: &str) -> String {
        self.context(id, raw)["snapshotToken"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn plan(message: &str) -> Value {
    json!({
        "message": message, "mode": "new", "resetAuthor": false, "skipHooks": false,
        "signOff": false, "signing": "followConfig", "allowEmpty": false, "coAuthors": [],
    })
}

fn commit_params(id: &str, raw: &str, message: &str, token: &str, operation: &str) -> Value {
    json!({
        "repositoryId": id, "worktreePathRaw": raw, "snapshotToken": token,
        "operationId": operation, "plan": plan(message),
    })
}

fn assert_stable_error(error: &Value, code: &str) {
    assert_eq!(error["code"], -32000, "{error}");
    assert_eq!(error["data"]["code"], code, "{error}");
    assert!(!error["message"].as_str().unwrap().is_empty());
}

#[test]
fn a_commit_streams_hook_output_as_notifications_then_answers_with_the_outcome() {
    let repo = Repo::new(true);
    repo.hook("pre-commit", "echo checking; echo lint ok >&2");
    let mut agent = Agent::spawn();
    let (id, raw) = agent.open(&repo);
    let context = agent.context(&id, &raw);
    assert_eq!(context["staged"]["counts"]["total"], 1);
    assert_eq!(context["identity"]["status"], "ok");
    let token = context["snapshotToken"].as_str().unwrap();
    let before = repo.head();

    let request = agent.send(
        "commit",
        commit_params(&id, &raw, "Add staged\n\nBody é\n", token, "op-1"),
    );
    let (events, response) = agent.until_response(request);
    let mut text = String::new();
    for (seq, event) in events.iter().enumerate() {
        assert_eq!(event["operationId"], "op-1");
        assert_eq!(event["event"], "output", "{event}");
        assert_eq!(event["seq"], seq);
        text.push_str(event["text"].as_str().unwrap());
    }
    // Git sends a hook's stdout to its own stderr.
    assert!(
        text.contains("checking\n") && text.contains("lint ok\n"),
        "{text}"
    );
    let result = &response["result"];
    assert_eq!(result["outcome"], "committed", "{response}");
    assert_eq!(result["head"]["state"], "commit");
    assert_eq!(result["head"]["oid"], repo.head());
    assert_ne!(repo.head(), before);
    assert_eq!(
        git(&repo.dir, &["log", "-1", "--format=%an <%ae>"]),
        "Example User <user@example.invalid>\n"
    );
    assert!(git(&repo.dir, &["log", "-1", "--format=%B"]).starts_with("Add staged\n\nBody é\n"));

    // The operation id is free again, and the old snapshot no longer matches.
    assert_stable_error(
        &agent.error("cancel_commit", json!({"operationId": "op-1"})),
        "unknown_operation",
    );
    let stale = agent.send("commit", commit_params(&id, &raw, "Again", token, "op-1"));
    let (_, response) = agent.until_response(stale);
    assert_eq!(response["result"]["code"], "stale_snapshot");
}

#[test]
fn a_hook_failure_is_a_failed_outcome_with_the_retained_tail() {
    let repo = Repo::new(true);
    repo.hook("pre-commit", "echo nope >&2; exit 3");
    let mut agent = Agent::spawn();
    let (id, raw) = agent.open(&repo);
    let token = agent.token(&id, &raw);
    let before = repo.head();
    let request = agent.send(
        "commit",
        commit_params(&id, &raw, "Blocked", &token, "op-2"),
    );
    let (_, response) = agent.until_response(request);
    assert_eq!(response["result"]["outcome"], "failed");
    assert_eq!(response["result"]["code"], 1);
    assert_eq!(response["result"]["output"]["stderr"], "nope\n");
    assert_eq!(repo.head(), before);
}

#[test]
fn cancel_commit_is_read_while_the_commit_runs_and_stops_the_hook() {
    let repo = Repo::new(true);
    repo.hook("pre-commit", "echo ready; sleep 60");
    let mut agent = Agent::spawn();
    let (id, raw) = agent.open(&repo);
    let token = agent.token(&id, &raw);
    let before = repo.head();
    let request = agent.send("commit", commit_params(&id, &raw, "Never", &token, "op-3"));
    // The hook is running once its first line arrives.
    let first = agent.next();
    assert_eq!(first["method"], "commit/event");
    assert_eq!(first["params"]["text"], "ready\n");

    // A second commit with the same operation id is refused while the first runs.
    let again = agent.error("commit", commit_params(&id, &raw, "Dup", &token, "op-3"));
    assert_eq!(again["code"], -32602, "{again}");

    let started = Instant::now();
    let cancel = agent.send("cancel_commit", json!({"operationId": "op-3"}));
    // The cancel is answered with null and the commit's own response follows, in either order.
    let (mut cancel_answer, mut commit_answer) = (None, None);
    while cancel_answer.is_none() || commit_answer.is_none() {
        let message = agent.next();
        if message["id"] == json!(cancel) {
            cancel_answer = Some(message);
        } else if message["id"] == json!(request) {
            commit_answer = Some(message);
        }
    }
    assert!(cancel_answer.unwrap()["result"].is_null());
    let response = commit_answer.unwrap();
    assert!(started.elapsed() < WAIT);
    assert_eq!(response["result"]["outcome"], "cancelled", "{response}");
    assert_eq!(
        response["result"]["head"],
        json!({"state": "commit", "oid": before})
    );
    assert_eq!(response["result"]["headMoved"], false);
    assert_eq!(response["result"]["indexChanged"], false);
    assert_eq!(repo.head(), before);
    assert!(!repo.dir.join(".git/index.lock").exists());
}

#[test]
fn a_changed_staged_set_is_stale_and_nothing_is_written() {
    let repo = Repo::new(true);
    let mut agent = Agent::spawn();
    let (id, raw) = agent.open(&repo);
    let token = agent.token(&id, &raw);
    repo.stage("late.txt", "late\n");
    let before = repo.head();
    let request = agent.send("commit", commit_params(&id, &raw, "Stale", &token, "op-4"));
    let (events, response) = agent.until_response(request);
    assert!(events.is_empty());
    let result = &response["result"];
    assert_eq!(result["outcome"], "error", "{response}");
    assert_eq!(result["code"], "stale_snapshot");
    assert_eq!(result["drift"]["stagedAdded"][0]["display"], "late.txt");
    assert_eq!(repo.head(), before);

    // A new review gives a token that commits.
    let token = agent.token(&id, &raw);
    let request = agent.send(
        "commit",
        commit_params(&id, &raw, "Reviewed", &token, "op-5"),
    );
    let (_, response) = agent.until_response(request);
    assert_eq!(response["result"]["outcome"], "committed");
}

#[test]
fn an_unset_identity_refuses_the_commit_with_its_own_code() {
    let repo = Repo::new(false);
    let mut agent = Agent::spawn();
    let (id, raw) = agent.open(&repo);
    let context = agent.context(&id, &raw);
    assert_eq!(context["identity"]["status"], "unset");
    assert_eq!(context["identity"]["code"], "identity_unset");
    let token = context["snapshotToken"].as_str().unwrap();
    let before = repo.head();
    let request = agent.send(
        "commit",
        commit_params(&id, &raw, "No author", token, "op-6"),
    );
    let (_, response) = agent.until_response(request);
    assert_eq!(response["result"]["outcome"], "error");
    assert_eq!(response["result"]["code"], "identity_unset");
    assert_eq!(repo.head(), before);
}

#[test]
fn output_notifications_are_capped_and_each_line_stays_under_the_limit() {
    let repo = Repo::new(true);
    // About 3 MiB of output, then a refusal: the stream stops at its cap, the tail stays.
    repo.hook(
        "pre-commit",
        "yes 0123456789abcdef | head -c 3000000 >&2; echo END >&2; exit 1",
    );
    let mut agent = Agent::spawn();
    let (id, raw) = agent.open(&repo);
    let token = agent.token(&id, &raw);
    let request = agent.send("commit", commit_params(&id, &raw, "Noisy", &token, "op-7"));
    let (events, response) = agent.until_response(request);
    let streamed: usize = events
        .iter()
        .filter(|event| event["event"] == "output")
        .map(|event| event["text"].as_str().unwrap().len())
        .sum();
    assert!(streamed <= 1024 * 1024, "{streamed}");
    assert!(streamed > 512 * 1024, "{streamed}");
    assert_eq!(
        events
            .iter()
            .filter(|event| event["event"] == "outputCapped")
            .count(),
        1
    );
    assert_eq!(response["result"]["outcome"], "failed");
    assert!(response["result"]["output"]["stderr"]
        .as_str()
        .unwrap()
        .ends_with("END\n"));
}

#[test]
fn closing_the_input_cancels_a_running_hook_and_the_agent_exits() {
    let repo = Repo::new(true);
    let pid_file = repo.dir.join("hook.pid");
    repo.hook(
        "pre-commit",
        &format!("echo $$ > '{}'; echo ready; sleep 60", pid_file.display()),
    );
    let mut agent = Agent::spawn();
    let (id, raw) = agent.open(&repo);
    let token = agent.token(&id, &raw);
    agent.send("commit", commit_params(&id, &raw, "Orphan", &token, "op-8"));
    assert_eq!(agent.next()["params"]["text"], "ready\n");
    let hook: i32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();

    drop(agent.stdin.take());
    let started = Instant::now();
    while agent.child.try_wait().unwrap().is_none() {
        assert!(started.elapsed() < WAIT, "the agent did not exit");
        thread::sleep(Duration::from_millis(20));
    }
    // The hook was stopped with its commit, not left behind.
    let proc = PathBuf::from(format!("/proc/{hook}"));
    for _ in 0..100 {
        if !proc.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("hook process {hook} is still running");
}

#[test]
fn requests_that_cannot_run_are_refused_before_anything_starts() {
    let repo = Repo::new(true);
    let mut agent = Agent::spawn();
    let (id, raw) = agent.open(&repo);
    let token = agent.token(&id, &raw);
    let before = repo.head();
    let good = || commit_params(&id, &raw, "x", &token, "op-9");

    // A token that was never issued, an unknown repository, an invalid plan, bad parameters.
    let mut forged = good();
    forged["snapshotToken"] = json!("forged");
    assert_eq!(
        agent.error("commit", forged),
        json!({
            "code": -32000,
            "data": {"code": "stale_snapshot"},
            "message": "The staged changes were not reviewed in this session or have been replaced; review them again before committing",
        })
    );
    let mut unknown = good();
    unknown["repositoryId"] = json!("r99");
    assert_stable_error(&agent.error("commit", unknown), "unknown_repository");
    let mut blank = good();
    blank["plan"]["message"] = json!("  ");
    assert_stable_error(&agent.error("commit", blank), "invalid_commit_plan");
    let mut no_operation = good();
    no_operation["operationId"] = json!("");
    assert_eq!(agent.error("commit", no_operation)["code"], -32602);
    let mut extra = good();
    extra["extra"] = json!(1);
    assert_eq!(agent.error("commit", extra)["code"], -32602);
    assert_eq!(agent.error("cancel_commit", json!({}))["code"], -32602);
    assert_stable_error(
        &agent.error("cancel_commit", json!({"operationId": "op-none"})),
        "unknown_operation",
    );
    assert_stable_error(
        &agent.error(
            "commit_preview",
            json!({"repositoryId": "r99", "worktreePathRaw": raw, "plan": plan("m")}),
        ),
        "unknown_repository",
    );
    assert_eq!(repo.head(), before);

    // Nothing above made the operation busy, and the preview writes nothing.
    let preview = agent.result(
        "commit_preview",
        json!({"repositoryId": id, "worktreePathRaw": raw, "plan": plan("Subject")}),
    );
    assert!(preview["command"].as_str().unwrap().starts_with("git "));
    assert_eq!(preview["message"], "Subject");
    assert_eq!(repo.head(), before);
    let request = agent.send("commit", good());
    let (_, response) = agent.until_response(request);
    assert_eq!(response["result"]["outcome"], "committed");

    // Closing the repository drops its snapshots with it.
    agent.result("close_repository", json!({"repositoryId": id}));
    assert_stable_error(&agent.error("commit", good()), "unknown_repository");
}

#[test]
fn the_preview_refuses_the_worktree_of_another_repository() {
    let repo = Repo::new(true);
    let other = Repo::new(true);
    let mut agent = Agent::spawn();
    let (id, _) = agent.open(&repo);
    let (_, foreign_raw) = agent.open(&other);
    let before = repo.head();
    assert_stable_error(
        &agent.error(
            "commit_preview",
            json!({"repositoryId": id, "worktreePathRaw": foreign_raw, "plan": plan("m")}),
        ),
        "path_outside_repository",
    );
    assert_eq!(repo.head(), before);
}

#[test]
fn a_newer_read_of_a_worktree_invalidates_the_older_token() {
    let repo = Repo::new(true);
    let mut agent = Agent::spawn();
    let (id, raw) = agent.open(&repo);
    let older = agent.token(&id, &raw);
    let newer = agent.token(&id, &raw);
    let before = repo.head();
    // The repository did not change, but a review is the latest read only.
    let stale = commit_params(&id, &raw, "Old", &older, "op-old");
    assert_stable_error(&agent.error("commit", stale), "stale_snapshot");
    assert_eq!(repo.head(), before);
    let request = agent.send("commit", commit_params(&id, &raw, "New", &newer, "op-new"));
    assert_eq!(
        agent.until_response(request).1["result"]["outcome"],
        "committed"
    );
}

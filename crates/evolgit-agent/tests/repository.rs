//! End-to-end: spawns the built agent with `--stdio` and drives the read-only
//! repository methods against a disposable repository created with real Git.
//!
//! This is Linux proof only: the agent runs as a native Linux process here. It
//! is NOT proof of the WSL transport, a distribution, or `wsl.exe`.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::{
    collections::BTreeSet,
    env,
    ffi::OsStr,
    fs,
    io::{BufRead, BufReader, Write},
    mem,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{self, Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

use evolgit_wire::base64;
use serde_json::{json, Value};

const AGENT: &str = env!("CARGO_BIN_EXE_evolgit-agent");

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "evolgit-t2-agent-{}-{nonce}-{sequence}",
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
                "temporary repository cleanup: {error}"
            );
        }
    }
}

fn git_output(cwd: &Path, args: &[&OsStr]) -> process::Output {
    let mut command = Command::new("git");
    for (name, _) in env::vars_os() {
        if name
            .to_ascii_uppercase()
            .as_encoded_bytes()
            .starts_with(b"GIT_")
        {
            command.env_remove(name);
        }
    }
    command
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
        .unwrap()
}

fn git_raw(cwd: &Path, args: &[&OsStr]) -> process::Output {
    let output = git_output(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn git(cwd: &Path, args: &[&str]) {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    git_raw(cwd, &args);
}

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    main: PathBuf,
    topic: PathBuf,
    non_utf8: PathBuf,
}

/// A main checkout with a linked worktree `topic` (merge conflict, staged
/// rename, unstaged edit, untracked file, upstream `main` one commit apart in
/// each direction) and a detached linked worktree whose name is not UTF-8.
fn fixture() -> Fixture {
    let temp = TempDir::new();
    let root = temp.0.clone();
    git(&root, &["init", "--template=", "-b", "main", "main repo"]);
    let main = root.join("main repo");
    git(&main, &["config", "core.autocrlf", "false"]);
    git(&main, &["config", "status.renames", "true"]);
    fs::write(main.join("tracked.txt"), "base\n").unwrap();
    fs::write(main.join("rename me.txt"), "rename base\n").unwrap();
    git(&main, &["add", "tracked.txt", "rename me.txt"]);
    git(&main, &["commit", "-m", "base"]);

    let topic = root.join("topic repo");
    git(&main, &["worktree", "add", "-b", "topic", "../topic repo"]);
    git(&topic, &["branch", "--set-upstream-to=main"]);
    fs::write(main.join("tracked.txt"), "main change\n").unwrap();
    git(&main, &["commit", "-am", "main change"]);
    fs::write(topic.join("tracked.txt"), "topic change\n").unwrap();
    git(&topic, &["commit", "-am", "topic change"]);
    let merge = git_output(
        &topic,
        &["merge".as_ref(), "--no-edit".as_ref(), "main".as_ref()],
    );
    assert_eq!(merge.status.code(), Some(1), "the merge must conflict");
    git(&topic, &["mv", "rename me.txt", "renamed file.txt"]);
    fs::write(topic.join("renamed file.txt"), "dirty\n").unwrap();
    fs::write(topic.join("new file.txt"), "untracked\n").unwrap();

    let non_utf8 = root.join(OsStr::from_bytes(b"non-utf8-\xff"));
    git_raw(
        &main,
        &[
            OsStr::new("worktree"),
            OsStr::new("add"),
            OsStr::new("--detach"),
            non_utf8.as_os_str(),
        ],
    );
    Fixture {
        _temp: temp,
        root,
        main,
        topic,
        non_utf8,
    }
}

/// What a read-only session must leave untouched: refs, every HEAD and the
/// size and mtime of every index (the main checkout's and each linked one).
#[derive(Debug, Eq, PartialEq)]
struct Snapshot {
    refs: Vec<u8>,
    git_dirs: Vec<GitDirState>,
}

/// A git dir, the contents of its `HEAD` and its index's mtime and size.
type GitDirState = (PathBuf, Vec<u8>, Option<(SystemTime, u64)>);

fn snapshot(main: &Path) -> Snapshot {
    let common = main.join(".git");
    let mut dirs = vec![common.clone()];
    let mut linked: Vec<_> = fs::read_dir(common.join("worktrees"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    linked.sort();
    dirs.extend(linked);
    let git_dirs = dirs
        .into_iter()
        .map(|dir| {
            let head = fs::read(dir.join("HEAD")).unwrap();
            let index = fs::metadata(dir.join("index"))
                .ok()
                .map(|meta| (meta.modified().unwrap(), meta.len()));
            (dir, head, index)
        })
        .collect();
    let refs = git_raw(
        main,
        &[
            OsStr::new("for-each-ref"),
            OsStr::new("--format=%(refname) %(objectname)"),
        ],
    )
    .stdout;
    Snapshot { refs, git_dirs }
}

struct Agent {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl Agent {
    fn spawn() -> Self {
        Self::spawn_command(Command::new(AGENT))
    }

    fn spawn_command(mut command: Command) -> Self {
        let mut child = command
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        }
    }

    /// Sends one request line and returns the full response envelope.
    fn call(&mut self, method: &str, params: Value) -> Value {
        let (response, events) = self.call_with_events(method, params);
        assert!(
            events.is_empty(),
            "unexpected events for {method}: {events:?}"
        );
        response
    }

    fn call_with_events(&mut self, method: &str, params: Value) -> (Value, Vec<Value>) {
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
        let mut events = Vec::new();
        loop {
            let mut line = String::new();
            assert_ne!(
                self.stdout.read_line(&mut line).unwrap(),
                0,
                "agent closed stdout"
            );
            let response: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(response["jsonrpc"], "2.0");
            if response.get("method").is_some() {
                assert!(response.get("id").is_none());
                events.push(response);
            } else {
                assert_eq!(response["id"], id);
                return (response, events);
            }
        }
    }

    fn result(&mut self, method: &str, params: Value) -> Value {
        let mut response = self.call(method, params);
        assert!(response.get("error").is_none(), "{method}: {response}");
        response
            .get_mut("result")
            .map(Value::take)
            .unwrap_or_else(|| panic!("{method}: no result in {response}"))
    }

    /// The `error` member of a failed call.
    fn error(&mut self, method: &str, params: Value) -> Value {
        let mut response = self.call(method, params);
        assert!(response.get("result").is_none(), "{method}: {response}");
        response["error"].take()
    }

    /// Closes stdin, the agent's cue to exit, and waits for it.
    fn finish(&mut self) -> ExitStatus {
        drop(self.stdin.take());
        self.child.wait().unwrap()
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

fn fixture_json(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../src-tauri/tests/fixtures/ipc")
        .join(name);
    serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap()
}

/// Same key sets and value types as the fixture; values are not compared.
/// Every element of an array must have the shape of some fixture element.
fn conforms(actual: &Value, expected: &Value) -> Result<(), String> {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            let keys = |fields: &serde_json::Map<String, Value>| -> BTreeSet<String> {
                fields.keys().cloned().collect()
            };
            if keys(actual) != keys(expected) {
                return Err(format!("keys {:?} != {:?}", keys(actual), keys(expected)));
            }
            actual.iter().try_for_each(|(key, value)| {
                conforms(value, &expected[key]).map_err(|e| format!("{key}: {e}"))
            })
        }
        (Value::Array(actual), Value::Array(expected)) => {
            actual.iter().enumerate().try_for_each(|(index, item)| {
                if expected.iter().any(|shape| conforms(item, shape).is_ok()) {
                    Ok(())
                } else {
                    Err(format!("[{index}] {item} matches no fixture element"))
                }
            })
        }
        (actual, expected) if mem::discriminant(actual) == mem::discriminant(expected) => Ok(()),
        (actual, expected) => Err(format!("{actual} is not the type of {expected}")),
    }
}

#[track_caller]
fn assert_shape(actual: &Value, fixture: &str) {
    assert_shape_of(actual, fixture, &fixture_json(fixture));
}

#[track_caller]
fn assert_shape_of(actual: &Value, fixture: &str, shape: &Value) {
    if let Err(error) = conforms(actual, shape) {
        panic!("{fixture}: {error}\nactual: {actual}");
    }
}

/// A core-range JSON-RPC error whose `data.code` is a code pinned in errors.json.
#[track_caller]
fn assert_stable_error(error: &Value, code: &str) {
    assert_eq!(error["code"], -32000, "{error}");
    assert_eq!(error["data"]["code"], code, "{error}");
    let fixture = fixture_json("errors.json");
    let pinned = fixture
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["code"] == code)
        .unwrap_or_else(|| panic!("{code} is not pinned in errors.json"));
    assert!(!error["message"].as_str().unwrap().is_empty());
    if code == "unknown_repository" || code == "not_a_repository" {
        assert_eq!(error["message"], pinned["message"]);
    }
}

fn path_str(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// Where Git cannot run, `hello` still answers and simply has no `git`: nothing is guessed.
#[test]
fn agent_reads_diff_details_without_changing_the_index_or_checkout() {
    let fixture = fixture();
    let raw = b"new-\xff.txt";
    let raw_path = fixture.topic.join(OsStr::from_bytes(raw));
    fs::write(&raw_path, b"raw content\n").unwrap();
    let binary = fixture.topic.join("binary");
    fs::write(&binary, b"x\0y").unwrap();
    git(&fixture.topic, &["add", "binary"]);
    let git_dir = git_raw(
        &fixture.topic,
        &["rev-parse".as_ref(), "--absolute-git-dir".as_ref()],
    )
    .stdout;
    let index = Path::new(OsStr::from_bytes(git_dir.strip_suffix(b"\n").unwrap())).join("index");
    let before_index = fs::read(&index).unwrap();
    let before = snapshot(&fixture.main);

    let mut agent = Agent::spawn();
    let opened = agent.result("open_repository", json!({"path": path_str(&fixture.topic)}));
    let params = |side: &str, path: &[u8]| {
        json!({
            "repositoryId": opened["id"],
            "worktreePathRaw": opened["root"]["raw"],
            "side": side,
            "pathRaw": base64::encode(path),
        })
    };
    let staged = agent.result("worktree_diff", params("staged", b"renamed file.txt"));
    assert_eq!(staged["side"], "staged");
    assert_eq!(staged["path"]["raw"], base64::encode(b"renamed file.txt"));
    assert_eq!(
        staged["originalPath"]["raw"],
        base64::encode(b"rename me.txt")
    );
    assert_eq!(staged["content"]["kind"], "patch");
    assert_eq!(staged["content"]["hunks"], json!([]));
    let unstaged = agent.result("worktree_diff", params("unstaged", b"renamed file.txt"));
    assert!(unstaged.get("originalPath").is_none());
    assert_eq!(
        unstaged["content"]["hunks"],
        json!([{
            "oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 1,
            "text": "@@ -1 +1 @@\n-rename base\n+dirty\n",
        }])
    );
    let untracked = agent.result("worktree_diff", params("untracked", raw));
    assert_eq!(untracked["path"]["raw"], base64::encode(raw));
    assert_eq!(
        untracked["content"],
        json!({"kind": "untracked", "text": "raw content\n"})
    );
    let unavailable = agent.result("worktree_diff", params("staged", b"binary"));
    assert_eq!(
        unavailable["content"],
        json!({"kind": "unavailable", "reason": "binary"})
    );
    let error = agent.error(
        "worktree_diff",
        params("untracked", b"../main repo/tracked.txt"),
    );
    assert_eq!(error["data"]["code"], "invalid_path");
    assert_eq!(
        error["message"],
        "Invalid path: Path is not a change on the requested side of this worktree"
    );

    assert_eq!(snapshot(&fixture.main), before);
    assert_eq!(fs::read(index).unwrap(), before_index);
    assert_eq!(fs::read(raw_path).unwrap(), b"raw content\n");
    assert_eq!(fs::read(binary).unwrap(), b"x\0y");
    assert_eq!(
        fs::read(fixture.topic.join("renamed file.txt")).unwrap(),
        b"dirty\n"
    );
    assert!(!fixture.topic.join("rename me.txt").exists());
}

#[test]
fn stage_actions_and_refusals_return_the_index_of_the_selected_worktree() {
    let fixture = fixture();
    let main = &fixture.main;
    let dir = &fixture.non_utf8;
    let foreign = fixture.root.join("foreign");
    git(
        &fixture.root,
        &["init", "--template=", "-b", "main", "foreign"],
    );
    fs::write(foreign.join("tracked.txt"), b"foreign\n").unwrap();
    git(&foreign, &["add", "-A"]);
    git(&foreign, &["commit", "-m", "foreign"]);
    let name = "tracked.txt";
    let base: String = (1..=24).map(|n| format!("[{n:02}]\n")).collect();
    let first = base.replace("[02]", "first");
    let both = first.replace("[18]", "second");
    fs::write(dir.join(name), &base).unwrap();
    git(dir, &["commit", "-am", "multi-hunk base"]);
    fs::write(dir.join(name), &both).unwrap();
    fs::write(dir.join("untracked"), b"new\n").unwrap();
    let read_index = |path: &Path| {
        git_raw(
            path,
            &["ls-files".as_ref(), "--stage".as_ref(), "-z".as_ref()],
        )
        .stdout
    };
    let index = || read_index(dir);
    let before = index();
    let main_before = read_index(main);
    let topic_before = read_index(&fixture.topic);
    let foreign_before = read_index(&foreign);
    let indexed_file = || git_raw(dir, &["show".as_ref(), ":tracked.txt".as_ref()]).stdout;
    let git_dir = git_raw(dir, &["rev-parse".as_ref(), "--absolute-git-dir".as_ref()]).stdout;
    let git_dir = Path::new(OsStr::from_bytes(git_dir.strip_suffix(b"\n").unwrap()));
    let index_file = git_dir.join("index");
    let before_bytes = fs::read(&index_file).unwrap();

    let mut agent = Agent::spawn();
    let opened = agent.result("open_repository", json!({"path": path_str(main)}));
    let other = agent.result("open_repository", json!({"path": path_str(&foreign)}));
    let worktree = base64::encode(dir.as_os_str().as_bytes());
    let params = json!({"repositoryId": opened["id"], "worktreePathRaw": worktree});
    let snapshot =
        |agent: &mut Agent| agent.result("commit_context", params.clone())["snapshotToken"].clone();
    let review = |agent: &mut Agent, side, index| {
        let mut diff_args = params.clone();
        diff_args["side"] = json!(side);
        diff_args["pathRaw"] = json!(base64::encode(name.as_bytes()));
        let diff = agent.result("worktree_diff", diff_args);
        json!({"kind": "hunk", "index": index, "pathRaw": base64::encode(name.as_bytes()), "review": diff["hunkReview"]})
    };
    let request = |direction: &str, scope: Value, token: Value| {
        let mut args = params.clone();
        args["direction"] = json!(direction);
        args["scope"] = scope;
        // Retain snapshotToken for existing hunk callers. The desktop uses
        // stageReviewToken so a pre-fix protocol-5 agent rejects the request.
        if args["scope"]["kind"] == "hunk" {
            args["snapshotToken"] = token;
        } else {
            args["stageReviewToken"] = token;
        }
        args["operationId"] = json!("action");
        args
    };
    let all = json!({"kind": "all"});
    let file = json!({"kind": "file", "pathRaw": base64::encode(b"untracked")});
    let expired = snapshot(&mut agent);
    let token = snapshot(&mut agent);
    let hunk = review(&mut agent, "unstaged", 0);
    let mut cross_repo = request("stage", hunk.clone(), token.clone());
    cross_repo["repositoryId"] = other["id"].clone();
    cross_repo["worktreePathRaw"] = other["root"]["raw"].clone();
    for unknown in [
        request("stage", all.clone(), json!("forged")),
        request("stage", all.clone(), expired),
        cross_repo,
    ] {
        let (response, events) = agent.call_with_events("worktree_stage", unknown);
        assert!(response.get("result").is_none());
        assert_eq!(
            response["error"],
            json!({
                "code": -32000,
                "data": {"code": "stale_snapshot"},
                "message": "The selected changes were not reviewed in this session or have been replaced; review them again before staging or unstaging",
            })
        );
        assert!(events.is_empty());
        assert_eq!(fs::read(&index_file).unwrap(), before_bytes);
        assert_eq!(read_index(&foreign), foreign_before);
        assert_eq!(fs::read(dir.join(name)).unwrap(), both.as_bytes());
        assert_eq!(fs::read(dir.join("untracked")).unwrap(), b"new\n");
    }

    let changed = both.replace("first", "changed since review");
    fs::write(dir.join(name), &changed).unwrap();
    let mut lazy_diff = params.clone();
    lazy_diff["snapshotToken"] = token.clone();
    lazy_diff["side"] = json!("unstaged");
    lazy_diff["pathRaw"] = json!(base64::encode(name.as_bytes()));
    let stale = agent.error("worktree_diff", lazy_diff.clone());
    assert_eq!(stale["data"]["code"], "stale_snapshot", "{stale}");
    for scope in [
        json!({"kind":"file","pathRaw":base64::encode(name.as_bytes())}),
        all.clone(),
    ] {
        let bulk = scope == all;
        let (response, events) =
            agent.call_with_events("worktree_stage", request("stage", scope, token.clone()));
        if bulk {
            assert_eq!(
                events,
                [
                    json!({"jsonrpc":"2.0","method":"worktree_stage/event","params":{
                        "operationId":"action","event":"changed","path":{"display":name,"raw":base64::encode(name.as_bytes())}
                    }})
                ]
            );
        } else {
            assert!(events.is_empty());
        }
        assert_eq!(
            response["error"]["data"]["code"], "stale_snapshot",
            "{response}"
        );
        assert_eq!(fs::read(&index_file).unwrap(), before_bytes);
        assert_eq!(fs::read(dir.join(name)).unwrap(), changed.as_bytes());
    }
    let error = agent.error(
        "worktree_stage",
        request("stage", hunk.clone(), token.clone()),
    );
    assert_eq!(error["code"], -32000);
    assert_eq!(error["data"]["code"], "stale_snapshot");
    assert_eq!(error["message"], "The selected changes no longer match; refresh and review them again before staging or unstaging");
    assert_eq!(fs::read(&index_file).unwrap(), before_bytes);
    assert_eq!(fs::read(dir.join(name)).unwrap(), changed.as_bytes());
    fs::write(dir.join(name), &both).unwrap();
    assert_eq!(
        agent.result("worktree_diff", lazy_diff)["hunkReview"],
        hunk["review"]
    );

    let lock = git_dir.join("index.lock");
    fs::write(&lock, b"external writer").unwrap();
    let (response, events) = agent.call_with_events(
        "worktree_stage",
        request("stage", hunk.clone(), token.clone()),
    );
    assert!(response.get("result").is_none());
    let error = &response["error"];
    assert_eq!(events, (1..=5).map(|attempt| json!({
        "jsonrpc": "2.0", "method": "worktree_stage/event", "params": {
            "operationId": "action", "attempt": attempt, "max": 5, "path": lock.to_string_lossy(),
        },
    })).collect::<Vec<_>>());
    assert_eq!(error["code"], -32000);
    assert_eq!(error["data"]["code"], "index_locked");
    assert_eq!(error["message"], format!("Another Git process holds the index lock {}. EvolGit does not remove it; wait for that process to finish, then retry", lock.display()));
    assert_eq!(fs::read(&lock).unwrap(), b"external writer");
    assert_eq!(fs::read(&index_file).unwrap(), before_bytes);
    fs::remove_file(lock).unwrap();

    let apply = |agent: &mut Agent, direction, scope, token| {
        let status = agent.result("worktree_stage", request(direction, scope, token));
        assert_eq!(status, agent.result("worktree_status", params.clone()));
        assert_eq!(read_index(main), main_before);
        assert_eq!(read_index(&fixture.topic), topic_before);
        assert_eq!(read_index(&foreign), foreign_before);
        assert_eq!(fs::read(dir.join(name)).unwrap(), both.as_bytes());
        assert_eq!(fs::read(dir.join("untracked")).unwrap(), b"new\n");
        status["groups"].clone()
    };
    let status = apply(&mut agent, "stage", hunk, token);
    assert_eq!(status["staged"][0]["path"]["display"], name);
    assert_eq!(status["unstaged"][0]["path"]["display"], name);
    assert_eq!(indexed_file(), first.as_bytes());
    let hunk = review(&mut agent, "staged", 0);
    let token = snapshot(&mut agent);
    let status = apply(&mut agent, "unstage", hunk, token);
    assert_eq!(status["staged"], json!([]));
    assert_eq!(index(), before);
    for (scope, staged) in [(file, 1), (all, 2)] {
        let token = snapshot(&mut agent);
        let status = apply(&mut agent, "stage", scope.clone(), token);
        assert_eq!(status["staged"].as_array().unwrap().len(), staged);
        assert_eq!(status["untracked"], json!([]));
        assert_eq!(
            indexed_file(),
            if staged == 1 {
                base.as_bytes()
            } else {
                both.as_bytes()
            }
        );
        let token = snapshot(&mut agent);
        let status = apply(&mut agent, "unstage", scope, token);
        assert_eq!(status["staged"], json!([]));
        assert_eq!(status["untracked"][0]["display"], "untracked");
        assert_eq!(index(), before);
    }
    assert_eq!(agent.finish().code(), Some(0));
}

#[test]
fn discard_protocol_5_previews_but_refuses_to_execute_without_proven_recovery() {
    let fixture = fixture();
    let dir = &fixture.main;
    let filename = "-new";
    fs::write(dir.join(filename), b"new file\n").unwrap();
    let mut agent = Agent::spawn();
    assert_eq!(agent.result("hello", json!({}))["protocolVersion"], 5);
    let opened = agent.result("open_repository", json!({"path": path_str(dir)}));
    let mut params = json!({
        "repositoryId": opened["id"],
        "worktreePathRaw": opened["root"]["raw"],
        "selection": {"scope": {"kind": "file", "pathRaw": base64::encode(filename.as_bytes())}}
    });
    let before = fs::read(dir.join(".git/index")).unwrap();
    let preview = agent.result("worktree_discard_preview", params.clone());
    assert_eq!(preview["steps"], json!([]));
    assert_eq!(preview["excludedNewFiles"][0]["display"], filename);
    assert_eq!(
        preview["recoveryUnavailableReason"],
        "Discard is unavailable because exact Undo has not been proven on Windows and WSL."
    );
    params["selection"]["deleteNewFiles"] = json!(true);
    let execute = |params: &Value, review: &Value| {
        let mut params = params.clone();
        params["review"] = review.clone();
        params["operationId"] = json!("discard-action");
        params
    };
    let unavailable = json!({
        "code": -32000,
        "data": {"code": "discard_unavailable"},
        "message": preview["recoveryUnavailableReason"],
    });
    let (response, events) =
        agent.call_with_events("worktree_discard", execute(&params, &preview["review"]));
    assert_eq!(response["error"], unavailable);
    assert!(events.is_empty());
    assert_eq!(fs::read(dir.join(filename)).unwrap(), b"new file\n");
    assert_eq!(fs::read(dir.join(".git/index")).unwrap(), before);

    let preview = agent.result("worktree_discard_preview", params.clone());
    assert_eq!(
        preview["steps"],
        json!([{
            "action": "deleteUntracked", "args": ["--literal-pathspecs", "clean", "-f", "--"],
            "paths": [{"raw": base64::encode(filename.as_bytes()), "display": filename}],
        }])
    );
    let (response, events) =
        agent.call_with_events("worktree_discard", execute(&params, &preview["review"]));
    assert_eq!(response["error"], unavailable);
    assert!(events.is_empty());
    assert_eq!(fs::read(dir.join(filename)).unwrap(), b"new file\n");
    assert_eq!(fs::read(dir.join(".git/index")).unwrap(), before);
    assert_eq!(agent.finish().code(), Some(0));
}

#[test]
fn discard_confirmation_is_refused_for_every_scope_with_a_held_lock_on_a_linked_worktree() {
    use std::os::unix::fs::MetadataExt;

    let fixture = fixture();
    let dir = &fixture.non_utf8;
    let base: String = (1..=24).map(|n| format!("[{n:02}]\n")).collect();
    fs::write(dir.join("a.txt"), &base).unwrap();
    fs::write(dir.join("keep.txt"), b"original\n").unwrap();
    git(dir, &["add", "a.txt", "keep.txt"]);
    git(dir, &["commit", "-m", "discard base"]);
    let staged = base.replace("[02]", "top edit");
    fs::write(dir.join("a.txt"), &staged).unwrap();
    fs::write(dir.join("keep.txt"), b"staged only\n").unwrap();
    fs::write(dir.join("new.txt"), b"staged new\n").unwrap();
    git(dir, &["add", "a.txt", "keep.txt", "new.txt"]);
    fs::write(dir.join("a.txt"), staged.replace("[22]", "bottom edit")).unwrap();
    fs::remove_file(dir.join("tracked.txt")).unwrap();
    fs::write(dir.join("-untracked new.txt"), b"untracked\n").unwrap();

    let git_dir = git_raw(dir, &["rev-parse".as_ref(), "--absolute-git-dir".as_ref()]).stdout;
    let git_dir = Path::new(OsStr::from_bytes(git_dir.strip_suffix(b"\n").unwrap()));
    let state = || {
        let files = [
            dir.join("a.txt"),
            dir.join("keep.txt"),
            dir.join("new.txt"),
            dir.join("-untracked new.txt"),
            fixture.main.join("tracked.txt"),
            fixture.main.join(".git/index"),
            git_dir.join("index"),
        ];
        assert!(!dir.join("tracked.txt").try_exists().unwrap());
        files.map(|path| (fs::read(&path).unwrap(), fs::metadata(path).unwrap().mode()))
    };
    let mut agent = Agent::spawn();
    let opened = agent.result("open_repository", json!({"path": path_str(&fixture.main)}));
    let target = json!({
        "repositoryId": opened["id"], "worktreePathRaw": base64::encode(dir.as_os_str().as_bytes()),
    });
    let request = |scope: Value| {
        let mut params = target.clone();
        params["selection"] = json!({"scope": scope});
        params
    };
    let file = request(json!({"kind": "file", "pathRaw": base64::encode(b"a.txt")}));
    let file_preview = agent.result("worktree_discard_preview", file.clone());
    let contract = fixture_json("worktree-discard.json");
    let restore_args = &contract["preview"]["steps"][0]["args"];
    assert_eq!(
        file_preview["steps"],
        json!([{
            "action": "restoreHead", "args": restore_args,
            "paths": [{"display": "a.txt", "raw": base64::encode(b"a.txt")}],
        }])
    );

    let mut bulk = request(json!({"kind": "all"}));
    let excluded = agent.result("worktree_discard_preview", bulk.clone());
    assert_eq!(excluded["excludedNewFiles"].as_array().unwrap().len(), 2);
    assert_eq!(excluded["steps"].as_array().unwrap().len(), 1);
    assert_eq!(excluded["steps"][0]["args"], *restore_args);
    bulk["selection"]["deleteNewFiles"] = json!(true);
    let bulk_preview = agent.result("worktree_discard_preview", bulk.clone());
    let actions: Vec<_> = bulk_preview["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        ["restoreHead", "deleteStagedNew", "deleteUntracked"]
    );

    let hunk = |agent: &mut Agent, path: &[u8], side: &str| {
        let mut params = target.clone();
        params["side"] = json!(side);
        params["pathRaw"] = json!(base64::encode(path));
        let diff = agent.result("worktree_diff", params);
        request(json!({
            "kind": "hunk", "index": 0, "side": side, "pathRaw": base64::encode(path),
            "review": diff["hunkReview"].as_str().unwrap(),
        }))
    };
    let unstaged = hunk(&mut agent, b"a.txt", "unstaged");
    let unstaged_preview = agent.result("worktree_discard_preview", unstaged.clone());
    assert_eq!(unstaged_preview["steps"].as_array().unwrap().len(), 1);
    let step = &unstaged_preview["steps"][0];
    assert_eq!(step["args"], contract["hunkPreview"]["steps"][0]["args"]);
    let patch = git_raw(
        dir,
        &[
            "diff".as_ref(),
            "--full-index".as_ref(),
            "--".as_ref(),
            "a.txt".as_ref(),
        ],
    );
    assert_eq!(step["patch"].as_str().unwrap().as_bytes(), patch.stdout);
    let staged = hunk(&mut agent, b"keep.txt", "staged");
    let staged_preview = agent.result("worktree_discard_preview", staged.clone());
    assert_eq!(staged_preview["steps"].as_array().unwrap().len(), 1);
    assert_eq!(
        staged_preview["steps"][0]["args"],
        json!([
            "-c",
            "apply.ignoreWhitespace=no",
            "apply",
            "-R",
            "--index",
            "--whitespace=nowarn",
            "-"
        ])
    );
    let partial = hunk(&mut agent, b"a.txt", "staged");
    assert_stable_error(
        &agent.error("worktree_discard_preview", partial),
        "invalid_path",
    );

    let lock = git_dir.join("index.lock");
    fs::write(&lock, b"external writer").unwrap();
    let before = state();
    for (mut params, review) in [
        (file.clone(), &file_preview["review"]),
        (bulk, &bulk_preview["review"]),
        (unstaged, &unstaged_preview["review"]),
        (staged, &staged_preview["review"]),
        (file, &json!("forged")),
    ] {
        params["review"] = json!(review.as_str().unwrap());
        params["operationId"] = json!("discard-action");
        // Agent::error also rejects any notifications, including worktree_discard/event.
        let error = agent.error("worktree_discard", params);
        assert_stable_error(&error, "discard_unavailable");
        assert_eq!(
            error["message"],
            contract["preview"]["recoveryUnavailableReason"]
        );
        assert_eq!(state(), before);
        assert_eq!(fs::read(&lock).unwrap(), b"external writer");
    }
    assert_eq!(agent.finish().code(), Some(0));
}

#[test]
fn control_bytes_at_the_raw_diff_limit_fit_the_agent_response() {
    const RAW_LIMIT: usize = 1024 * 1024;
    let fixture = fixture();
    let dir = &fixture.main;
    let path = dir.join("escaping");
    fs::write(&path, [1]).unwrap();
    git(dir, &["add", "escaping"]);
    let mut agent = Agent::spawn();
    let opened = agent.result("open_repository", json!({"path": path_str(dir)}));
    let params = json!({
        "repositoryId": opened["id"], "worktreePathRaw": opened["root"]["raw"],
        "side": "staged", "pathRaw": base64::encode(b"escaping"),
    });
    let small = agent.result("worktree_diff", params.clone());
    let content = &small["content"];
    let overhead = content["header"].as_str().unwrap().len()
        + content["hunks"][0]["text"].as_str().unwrap().len()
        - 1;
    let payload = vec![1; RAW_LIMIT - overhead];
    fs::write(&path, &payload).unwrap();
    git(dir, &["add", "escaping"]);
    let before = fs::read(dir.join(".git/index")).unwrap();
    let result = agent.result("worktree_diff", params.clone());
    let content = &result["content"];
    let header = content["header"].as_str().unwrap();
    let hunk = content["hunks"][0]["text"].as_str().unwrap();
    assert_eq!(header.len() + hunk.len(), RAW_LIMIT);
    assert_eq!(hunk.bytes().filter(|&b| b == 1).count(), payload.len());
    assert!(serde_json::to_vec(&result).unwrap().len() > 5 * RAW_LIMIT);
    assert_eq!(fs::read(dir.join(".git/index")).unwrap(), before);
    assert_eq!(fs::read(&path).unwrap(), payload);

    fs::write(&path, vec![1; payload.len() + 1]).unwrap();
    git(dir, &["add", "escaping"]);
    let before = fs::read(dir.join(".git/index")).unwrap();
    let result = agent.result("worktree_diff", params);
    assert_eq!(
        result["content"],
        json!({"kind": "unavailable", "reason": "tooLarge"})
    );
    assert_eq!(fs::read(dir.join(".git/index")).unwrap(), before);
    assert_eq!(agent.finish().code(), Some(0));
}

#[test]
fn hello_has_no_git_when_git_cannot_run() {
    let mut command = Command::new(AGENT);
    command.env("PATH", "");
    let mut agent = Agent::spawn_command(command);
    let hello = agent.result("hello", json!({}));
    assert_eq!(hello["protocolVersion"], 5);
    assert!(hello.get("git").is_none(), "{hello}");
}

#[test]
fn agent_serves_the_read_only_methods_against_real_repositories() {
    let fixture = fixture();
    let before = snapshot(&fixture.main);
    let mut agent = Agent::spawn();

    let hello = agent.result("hello", json!({}));
    assert!(hello["agentVersion"].is_string());
    assert_eq!(hello["protocolVersion"], 5);

    let main = agent.result("open_repository", json!({"path": path_str(&fixture.main)}));
    assert_shape(&main, "repository-main.json");
    assert_eq!(main["root"]["display"], path_str(&fixture.main));
    assert_eq!(main["kind"], "normal");
    assert_eq!(main["isLinkedWorktree"], false);
    assert_eq!(main["location"], json!({"kind": "native"}));
    assert_eq!(main["warnings"], json!([]));
    assert!(main["git"]["version"]
        .as_str()
        .unwrap()
        .starts_with("git version "));
    // `hello` reports the same Git capabilities (the GitDto shape) before any repository is open.
    assert_eq!(hello["git"], main["git"]);

    let topic = agent.result("open_repository", json!({"path": path_str(&fixture.topic)}));
    assert_shape(&topic, "repository-main.json");
    assert_eq!(topic["isLinkedWorktree"], true);
    assert_eq!(topic["commonDir"], main["commonDir"]);
    assert_ne!(topic["id"], main["id"], "ids are per open call");
    let (main_id, topic_id) = (main["id"].as_str().unwrap(), topic["id"].as_str().unwrap());

    let listing = agent.result("list_worktrees", json!({"repositoryId": topic_id}));
    assert_shape(&listing, "worktrees.json");
    let entries = listing.as_array().unwrap();
    assert_eq!(entries.len(), 3);
    let entry_at = |path: &Path| {
        entries
            .iter()
            .find(|entry| entry["path"]["display"] == path.to_string_lossy().as_ref())
            .unwrap_or_else(|| panic!("{} is not listed", path.display()))
    };
    let main_entry = entry_at(&fixture.main);
    assert_eq!(
        (&main_entry["kind"], &main_entry["isSelectedRoot"]),
        (&json!("main"), &json!(false))
    );
    let topic_entry = entry_at(&fixture.topic);
    assert_eq!(topic_entry["kind"], "linked");
    assert_eq!(topic_entry["branch"], "refs/heads/topic");
    assert_eq!(topic_entry["isSelectedRoot"], true);
    let non_utf8_entry = entry_at(&fixture.non_utf8);
    assert_eq!(non_utf8_entry["detached"], true);
    let raw = non_utf8_entry["path"]["raw"].as_str().unwrap();
    assert_eq!(
        base64::decode(raw).unwrap(),
        fixture.non_utf8.as_os_str().as_bytes()
    );

    let status = agent.result(
        "worktree_status",
        json!({"repositoryId": topic_id, "worktreePathRaw": topic_entry["path"]["raw"]}),
    );
    // Git reports a staged rename's unstaged edit with the original path too,
    // which status.json only shows for the staged entry.
    let mut status_shape = fixture_json("status.json");
    let staged_shape = status_shape["groups"]["staged"].clone();
    status_shape["groups"]["unstaged"]
        .as_array_mut()
        .unwrap()
        .extend(staged_shape.as_array().unwrap().iter().cloned());
    assert_shape_of(&status, "status.json", &status_shape);
    assert_eq!(status["worktree"], *topic_entry);
    assert_eq!(
        status["branch"]["head"],
        json!({"kind": "named", "name": "topic"})
    );
    assert_eq!(status["branch"]["upstream"], "main");
    assert_eq!(
        status["branch"]["aheadBehind"],
        json!({"ahead": 1, "behind": 1})
    );
    let groups = &status["groups"];
    assert_eq!(groups["conflicted"][0]["path"]["display"], "tracked.txt");
    assert_eq!(groups["conflicted"][0]["kind"], "bothModified");
    assert_eq!(groups["staged"][0]["kind"], "renamed");
    assert_eq!(
        groups["staged"][0]["originalPath"]["display"],
        "rename me.txt"
    );
    assert_eq!(groups["unstaged"][0]["kind"], "modified");
    assert_eq!(groups["untracked"][0]["display"], "new file.txt");

    // The raw (non-UTF-8) path from the listing is what status accepts back.
    let detached = agent.result(
        "worktree_status",
        json!({"repositoryId": main_id, "worktreePathRaw": raw}),
    );
    assert_eq!(detached["worktree"], *non_utf8_entry);
    assert_eq!(detached["branch"]["head"], json!({"kind": "detached"}));

    // Errors keep the slice 1 stable codes in the core range.
    let outside = base64::encode(b"/outside");
    for (method, params, code) in [
        (
            "list_worktrees",
            json!({"repositoryId": "r99"}),
            "unknown_repository",
        ),
        (
            "worktree_status",
            json!({"repositoryId": "r99", "worktreePathRaw": outside}),
            "unknown_repository",
        ),
        (
            "worktree_status",
            json!({"repositoryId": main_id, "worktreePathRaw": outside}),
            "path_outside_repository",
        ),
        (
            "worktree_status",
            json!({"repositoryId": main_id, "worktreePathRaw": ""}),
            "invalid_path",
        ),
        (
            "open_repository",
            json!({"path": path_str(&fixture.root)}),
            "not_a_repository",
        ),
        (
            "open_repository",
            json!({"path": "relative/path"}),
            "invalid_path",
        ),
        (
            "close_repository",
            json!({"repositoryId": "r99"}),
            "unknown_repository",
        ),
    ] {
        assert_stable_error(&agent.error(method, params), code);
    }
    let invalid = agent.error("list_worktrees", json!({"repository_id": main_id}));
    assert_eq!(invalid["code"], -32602, "{invalid}");

    assert_eq!(
        agent.call("close_repository", json!({"repositoryId": main_id}))["result"],
        Value::Null
    );
    assert_stable_error(
        &agent.error("list_worktrees", json!({"repositoryId": main_id})),
        "unknown_repository",
    );
    assert_stable_error(
        &agent.error("close_repository", json!({"repositoryId": main_id})),
        "unknown_repository",
    );
    // Another handle opened from the same process keeps working.
    assert!(agent
        .result("list_worktrees", json!({"repositoryId": topic_id}))
        .is_array());

    // `commit` exists now (see tests/commit.rs) and refuses what is not a complete request;
    // nothing else that writes does.
    assert_eq!(agent.error("commit", json!({}))["code"], -32602);
    assert_eq!(agent.error("stage", json!({}))["code"], -32601);
    assert_eq!(agent.finish().code(), Some(0));
    assert_eq!(
        snapshot(&fixture.main),
        before,
        "the session changed the repository"
    );
}

#[test]
fn shape_check_rejects_missing_keys_and_wrong_types() {
    let shape = json!({"a": "x", "b": [{"c": 1}]});
    assert!(conforms(&json!({"a": "y", "b": [{"c": 2}, {"c": 3}]}), &shape).is_ok());
    assert!(conforms(&json!({"a": "y", "b": []}), &shape).is_ok());
    for actual in [
        json!({"a": "y"}),
        json!({"a": "y", "b": [], "extra": 1}),
        json!({"a": 1, "b": []}),
        json!({"a": "y", "b": [{"c": "2"}]}),
        json!({"a": "y", "b": [{"d": 1}]}),
    ] {
        assert!(conforms(&actual, &shape).is_err(), "{actual}");
    }
}

#[test]
fn snapshot_notices_ref_and_index_changes() {
    let fixture = fixture();
    let before = snapshot(&fixture.main);
    assert_eq!(snapshot(&fixture.main), before);

    git(&fixture.main, &["branch", "extra"]);
    let with_ref = snapshot(&fixture.main);
    assert_ne!(with_ref, before);

    fs::write(fixture.main.join("added.txt"), "x\n").unwrap();
    git(&fixture.main, &["add", "added.txt"]);
    assert_ne!(snapshot(&fixture.main), with_ref);
}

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
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        assert_ne!(
            self.stdout.read_line(&mut line).unwrap(),
            0,
            "agent closed stdout"
        );
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], id);
        response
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

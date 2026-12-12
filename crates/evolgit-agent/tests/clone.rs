//! End-to-end: the built agent clones inside its own environment and keeps its
//! host-key trust store, over its stdio protocol (T8, protocol 4). Disposable
//! repositories, disposable destinations and a disposable HOME everywhere; real
//! Git where a clone has to run and stand-in tools where a case must not.
//!
//! This is Linux proof only: the agent runs as a native Linux process here. It is
//! NOT proof of WSL, a distribution, or that a clone through `wsl.exe` behaves.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::{
    collections::HashMap,
    env, fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{self, Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{json, Value};

const AGENT: &str = env!("CARGO_BIN_EXE_evolgit-agent");
const WAIT: Duration = Duration::from_secs(30);

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "evolgit-t8-agent-{name}-{}-{nonce}-{sequence}",
            process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn dir(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(&path).unwrap();
        path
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
    for (name, _) in env::vars_os() {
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

fn git(cwd: &Path, args: &[&str]) {
    let mut command = Command::new("git");
    isolate(&mut command);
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
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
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

/// The agent with one reader thread, so a notification the test did not expect
/// cannot hang it: every line is kept, by id or by operation.
struct Agent {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<Value>,
    next_id: i64,
    responses: HashMap<i64, Value>,
    notifications: Vec<Value>,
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
        let stdout: ChildStdout = child.stdout.take().unwrap();
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => match serde_json::from_str::<Value>(&line) {
                        Ok(value) => {
                            if sender.send(value).is_err() {
                                return;
                            }
                        }
                        Err(_) => return,
                    },
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
            next_id: 1,
            responses: HashMap::new(),
            notifications: Vec::new(),
        }
    }

    fn send(&mut self, method: &str, params: Value) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
        id
    }

    /// Reads lines until `id` was answered; notifications are kept in order.
    fn fill_until(&mut self, id: i64) {
        while !self.responses.contains_key(&id) {
            let message = self
                .lines
                .recv_timeout(WAIT)
                .unwrap_or_else(|error| panic!("no answer to request {id}: {error}"));
            match message.get("method").and_then(Value::as_str) {
                Some(_) => self.notifications.push(message),
                None => {
                    let answered = message["id"].as_i64().unwrap();
                    self.responses.insert(answered, message);
                }
            }
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        self.fill_until(id);
        self.responses.remove(&id).unwrap()
    }

    fn result(&mut self, method: &str, params: Value) -> Value {
        let mut response = self.call(method, params);
        assert!(response.get("error").is_none(), "{method}: {response}");
        response
            .get_mut("result")
            .map(Value::take)
            .unwrap_or_else(|| panic!("{method}: no result in {response}"))
    }

    fn error(&mut self, method: &str, params: Value) -> Value {
        let mut response = self.call(method, params);
        assert!(response.get("result").is_none(), "{method}: {response}");
        response["error"].take()
    }

    /// The `clone/event` notifications of one operation, in the order they came.
    fn events(&mut self, operation: &str) -> Vec<Value> {
        self.notifications
            .iter()
            .filter(|line| line["method"] == "clone/event")
            .filter(|line| line["params"]["operationId"] == operation)
            .map(|line| line["params"].clone())
            .collect()
    }

    fn finish(&mut self) {
        drop(self.stdin.take());
        let status = self.child.wait().unwrap();
        assert_eq!(status.code(), Some(0), "the agent did not exit cleanly");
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

/// A repository to clone from, with a `file://` URL and its plain path.
fn source(temp: &TempDir) -> (PathBuf, String) {
    let root = temp.dir("upstream");
    let repo = root.join("source repo");
    git(&root, &["init", "--template=", "-b", "main", "source repo"]);
    for name in ["one.txt", "two.txt", "three.txt"] {
        fs::write(repo.join(name), format!("{name}\n")).unwrap();
    }
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "base"]);
    let url = format!("file://{}", repo.display());
    (repo, url)
}

fn plan(temp: &TempDir, url: &str, folder: &str) -> Value {
    plan_of(temp, url, folder, "op1")
}

fn plan_of(temp: &TempDir, url: &str, folder: &str, operation_id: &str) -> Value {
    json!({
        "plan": {
            "parent": temp.path("dest").to_string_lossy(),
            "folder": folder,
            "url": url,
        },
        "operationId": operation_id,
    })
}

fn output_text(events: &[Value]) -> String {
    events
        .iter()
        .filter(|event| event["event"] == "output")
        .map(|event| event["text"].as_str().unwrap_or_default())
        .collect()
}

#[test]
fn the_agent_clone_disables_credential_helper_prompts() {
    let temp = TempDir::new("gcm");
    let bin = temp.dir("bin");
    let argv = temp.path("argv");
    let interactive = temp.path("interactive");
    write_executable(
        &bin.join("git"),
        &format!(
            "printf '%s\\n' \"$@\" > '{}'\nprintf '%s' \"$GCM_INTERACTIVE\" > '{}'\necho 'fatal: repository not found' >&2\nexit 128",
            argv.display(),
            interactive.display()
        ),
    );
    let mut command = Command::new(AGENT);
    command
        .env("PATH", path_with(&bin))
        .env("GCM_INTERACTIVE", "always");
    let mut agent = Agent::spawn_command(command);
    let result = agent.result(
        "clone",
        plan(&temp, "https://git.example.invalid/owner/repo.git", "repo"),
    );
    assert_eq!(result["outcome"], "failed", "{result}");
    assert_eq!(result["code"], "clone_repository_not_found");
    assert_eq!(result["exitCode"], 128);
    assert_eq!(result["disk"]["state"], "nothing");
    assert!(!temp.path("dest/repo").exists());
    assert!(fs::read_to_string(argv)
        .unwrap()
        .contains("-c\ncredential.interactive=never\n"));
    assert_eq!(fs::read_to_string(interactive).unwrap(), "never");
    agent.finish();
}

#[test]
fn the_agent_reports_a_noninteractive_credential_failure_as_authentication() {
    let temp = TempDir::new("auth");
    let bin = temp.dir("bin");
    let stderr = "fatal: unable to get password from user\n";
    write_executable(
        &bin.join("git"),
        &format!("printf '%s' '{stderr}' >&2\nexit 128"),
    );
    let mut command = Command::new(AGENT);
    isolate(&mut command);
    command.env("PATH", path_with(&bin)).env("HOME", &temp.0);
    let mut agent = Agent::spawn_command(command);
    let params = plan(&temp, "https://gitlab.com/owner/repo.git", "repo");
    let result = agent.result("clone", params.clone());
    assert_eq!(result["outcome"], "failed", "{result}");
    assert_eq!(result["code"], "clone_authentication_failed");
    assert_eq!(result["exitCode"], 128);
    assert_eq!(
        result["output"],
        json!({"stdout": "", "stderr": stderr, "truncated": false})
    );
    assert_eq!(output_text(&agent.events("op1")), stderr);
    assert_eq!(result["plan"], params["plan"]);
    assert_eq!(
        result["destination"]["display"],
        temp.path("dest/repo").to_string_lossy().as_ref()
    );
    assert_eq!(result["disk"]["state"], "nothing");
    assert!(!temp.path("dest/repo").exists());
    agent.finish();
}

#[test]
fn a_custom_ssh_command_owns_trust_and_is_not_replaced() {
    for setting in ["GIT_SSH_COMMAND", "GIT_SSH", "core.sshCommand"] {
        let temp = TempDir::new("custom-ssh");
        let bin = temp.dir("bin");
        let known_hosts = temp.path("known_hosts");
        fs::write(&known_hosts, "# unchanged\n").unwrap();
        write_executable(&bin.join("ssh"), "exit 2");
        write_executable(&bin.join("ssh-keyscan"), "exit 2");
        write_executable(
            &bin.join("git"),
            &format!(
                "for arg in \"$@\"; do\n\
                   if [ \"$arg\" = config ]; then\n\
                     case \"$*\" in *'config --get core.sshCommand') ;; *) exit 2;; esac\n\
                     if [ '{setting}' = core.sshCommand ]; then echo custom-ssh; exit 0; fi\n\
                     exit 1\n\
                   fi\n\
                 done\n\
                 printf '%s|%s' \"$GIT_SSH_COMMAND\" \"$GIT_SSH\"\n\
                 echo 'Host key verification failed.' >&2\n\
                 exit 128"
            ),
        );
        let mut command = Command::new(AGENT);
        command
            .env("PATH", path_with(&bin))
            .env("HOME", &temp.0)
            .env_remove("GIT_SSH_COMMAND")
            .env_remove("GIT_SSH");
        let expected = match setting {
            "GIT_SSH_COMMAND" => "custom-ssh|",
            "GIT_SSH" => "|custom-ssh",
            _ => "|",
        };
        if setting != "core.sshCommand" {
            command.env(setting, "custom-ssh");
        }
        let mut agent = Agent::spawn_command(command);
        let result = agent.result("clone", ssh_plan(&temp));
        assert_eq!(result["outcome"], "failed", "{setting}: {result}");
        assert_eq!(result["code"], "clone_host_key_external_trust_required");
        assert_eq!(result["exitCode"], 128);
        assert!(output_text(&agent.events("op1")).contains(expected));
        assert_eq!(result["disk"]["state"], "nothing");
        assert!(!temp.path("dest/repo").exists());
        assert_eq!(fs::read_to_string(&known_hosts).unwrap(), "# unchanged\n");
        agent.finish();
    }
}

#[test]
fn core_ssh_command_conditional_on_the_clones_git_directory_is_preserved() {
    let temp = TempDir::new("conditional-ssh");
    let bin = temp.dir("bin");
    let parent = temp.dir("dest");
    let config = temp.path("gitconfig");
    let included = temp.path("included-config");
    let custom = bin.join("custom-ssh");
    write_executable(&bin.join("ssh"), "exit 2");
    write_executable(&bin.join("ssh-keyscan"), "exit 2");
    write_executable(
        &custom,
        "echo 'Host key verification failed.' >&2\nexit 255",
    );
    fs::write(
        &included,
        format!("[core]\n\tsshCommand = {}\n", custom.display()),
    )
    .unwrap();
    fs::write(
        &config,
        format!(
            "[includeIf \"gitdir:{}/repo/.git\"]\n\tpath = {}\n",
            parent.display(),
            included.file_name().unwrap().to_string_lossy()
        ),
    )
    .unwrap();
    let setup = |program| {
        let mut command = Command::new(program);
        command
            .env("PATH", path_with(&bin))
            .env("HOME", &temp.0)
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_SSH_VARIANT", "ssh")
            .env_remove("GIT_SSH_COMMAND")
            .env_remove("GIT_SSH");
        command
    };
    // Prove the fixture's conditional setting really reaches the stock clone.
    let plain = setup("git")
        .arg("-C")
        .arg(&parent)
        .args([
            "clone",
            "--",
            "ssh://git@git.example.invalid:2222/owner/repo.git",
            "repo",
        ])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&plain.stderr).contains("Host key verification failed."),
        "{plain:?}"
    );
    let mut agent = Agent::spawn_command(setup(AGENT));
    let result = agent.result("clone", ssh_plan(&temp));
    assert_eq!(result["outcome"], "failed", "{result}");
    assert_eq!(result["code"], "clone_host_key_external_trust_required");
    assert_eq!(result["exitCode"], 128);
    assert!(output_text(&agent.events("op1")).contains("Host key verification failed."));
    assert_eq!(result["disk"]["state"], "nothing");
    assert!(!parent.join("repo").exists());
    agent.finish();

    fs::write(&included, "[user]\nemail = owner@example.invalid\n").unwrap();
    let host_key = keypair(&temp.dir("keys"), "host");
    let known_hosts = temp.path("known_hosts");
    write_executable(&bin.join("ssh"), &format!(
        "printf '%s\\n' 'hostname {SSH_HOST}' 'port {SSH_PORT}' 'globalknownhostsfile none' 'userknownhostsfile {}'",
        known_hosts.display()
    ));
    write_executable(
        &bin.join("ssh-keyscan"),
        &format!("echo '{SSH_HOST} {host_key}'"),
    );
    let mut agent = Agent::spawn_command(setup(AGENT));
    let result = agent.result("clone", ssh_plan(&temp));
    assert_eq!(result["outcome"], "hostKeyRequired", "{result}");
    assert_eq!(
        result["report"]["keys"][0]["fingerprintSha256"],
        fingerprint(&host_key)
    );
    assert!(agent.events("op1").is_empty());
    assert!(!known_hosts.exists());
    assert!(!parent.join("repo").exists());
    agent.finish();
}

#[test]
fn hello_reports_protocol_4() {
    let mut agent = Agent::spawn();
    let hello = agent.result("hello", json!({}));
    assert_eq!(hello["protocolVersion"], 4);
    agent.finish();
}

#[test]
fn a_clone_from_a_file_url_and_from_a_plain_path_writes_the_repository_and_opens_it() {
    let temp = TempDir::new("clone");
    fs::create_dir_all(temp.path("dest")).unwrap();
    let (repo, url) = source(&temp);
    let mut agent = Agent::spawn();
    // A `file://` clone of real Git prints the phases it runs; a clone from a plain
    // local path is a copy Git optimises, so it may print none.
    let mut saw_phase = false;

    for (index, (folder, source)) in [
        ("from url", url.clone()),
        ("from path", repo.display().to_string()),
    ]
    .into_iter()
    .enumerate()
    {
        let operation = format!("op{}", index + 1);
        let id = agent.send("clone", plan_of(&temp, &source, folder, &operation));
        agent.fill_until(id);
        let response = agent.responses.remove(&id).unwrap();
        assert!(response.get("error").is_none(), "{response}");
        let result = &response["result"];
        assert_eq!(result["outcome"], "cloned", "{result}");
        assert_eq!(result["disk"]["state"], "cloned", "{result}");
        assert_eq!(
            result["plan"]["folder"], folder,
            "the plan it ran with comes back"
        );
        let destination = temp.path("dest").join(folder);
        assert_eq!(
            result["destination"]["display"],
            destination.to_string_lossy().as_ref()
        );
        // Git finished and the events were streamed as it ran, in order, each one
        // naming the clone it belongs to.
        let events = agent.events(&operation);
        let text = output_text(&events);
        assert!(text.contains("Cloning into"), "{text}");
        let seqs: Vec<u64> = events
            .iter()
            .filter(|event| event["event"] == "output")
            .map(|event| event["seq"].as_u64().unwrap())
            .collect();
        assert!(seqs.iter().copied().eq(0..seqs.len() as u64), "{seqs:?}");
        saw_phase |= events.iter().any(|event| event["event"] == "phase");
        // Nothing treated the destination as a repository before it was asked: the
        // agent's own open does that, and it answers what Open answers.
        let opened = agent.result(
            "open_repository",
            json!({"path": destination.to_string_lossy()}),
        );
        assert_eq!(
            opened["root"]["display"],
            destination.to_string_lossy().as_ref()
        );
        // A second clone into the folder Git just filled is refused by the core,
        // and nothing is overwritten.
        let refused = agent.send("clone", plan_of(&temp, &url, folder, "again"));
        agent.fill_until(refused);
        let response = agent.responses.remove(&refused).unwrap();
        assert_eq!(
            response["result"]["outcome"], "error",
            "a filled destination was not refused: {response}"
        );
        assert_eq!(
            response["result"]["code"], "clone_destination_not_empty",
            "{response}"
        );
    }
    assert!(saw_phase, "the progress Git printed was never reported");
    agent.finish();
}

/// A Git that leaves a half-received clone behind, prints two progress lines and
/// then waits for Stop.
fn slow_git(temp: &TempDir, pid_file: &Path) -> PathBuf {
    let program = temp.path("slow-git");
    write_executable(
        &program,
        &format!(
            "for arg in \"$@\"; do [ \"$arg\" = --version ] && exit 0; done\n\
             parent=''\n\
             last=''\n\
             prev=''\n\
             for arg in \"$@\"; do\n\
             \x20 [ \"$prev\" = \"-C\" ] && parent=$arg\n\
             \x20 prev=$arg\n\
             \x20 last=$arg\n\
             done\n\
             dest=\"$parent/$last\"\n\
             mkdir -p \"$dest/sub\"\n\
             echo partial > \"$dest/partial.txt\"\n\
             echo deep > \"$dest/sub/deep.txt\"\n\
             echo $$ > '{}'\n\
             echo 'Counting objects:   5% (1/20)' >&2\n\
             echo 'Receiving objects:  10% (1/10), 1.00 KiB | 1.00 MiB/s' >&2\n\
             sleep 20",
            pid_file.display()
        ),
    );
    program
}

/// The `PATH` of a test agent: the stand-in tools first, then whatever the machine
/// has (a stand-in script needs the shell's own programs, and `ssh-keygen` is real).
fn path_with(tools: &Path) -> std::ffi::OsString {
    let mut path = tools.as_os_str().to_owned();
    if let Some(rest) = env::var_os("PATH") {
        path.push(":");
        path.push(rest);
    }
    path
}

/// The agent started with `program` as the `git` of `PATH`.
fn agent_with(temp: &TempDir, program: &Path) -> Agent {
    let tools = temp.dir("bin");
    write_executable(
        &tools.join("git"),
        &format!("exec '{}' \"$@\"", program.display()),
    );
    let mut command = Command::new(AGENT);
    command.env("PATH", path_with(&tools));
    Agent::spawn_command(command)
}

/// True once the process no longer exists or is only an unreaped zombie.
fn is_gone(pid: u32) -> bool {
    match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(stat) => stat
            .rsplit_once(')')
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
    }
}

#[test]
fn a_running_clone_reports_phases_while_git_runs_and_cancel_stops_it() {
    let temp = TempDir::new("cancel");
    fs::create_dir_all(temp.path("dest")).unwrap();
    let pid_file = temp.path("git.pid");
    let mut agent = agent_with(&temp, &slow_git(&temp, &pid_file));

    let id = agent.send(
        "clone",
        plan(&temp, "https://git.example.invalid/owner/repo.git", "repo"),
    );
    // The notifications arrive while Git is still running: phases in the order Git
    // printed them, then its output.
    let mut phases = Vec::new();
    let deadline = Instant::now() + WAIT;
    while phases.len() < 2 {
        assert!(Instant::now() < deadline, "no phases arrived");
        let message = agent.lines.recv_timeout(WAIT).unwrap();
        if message["method"] != "clone/event" {
            agent.notifications.push(message);
            continue;
        }
        let event = &message["params"];
        if event["event"] == "phase" {
            phases.push((
                event["phase"].as_str().unwrap().to_string(),
                event["percent"].clone(),
            ));
        }
        agent.notifications.push(message);
    }
    assert_eq!(
        phases,
        [
            ("counting".to_string(), json!(5)),
            ("receiving".to_string(), json!(10))
        ]
    );
    let destination = temp.path("dest").join("repo");
    assert!(destination.join("partial.txt").exists());

    // Cancel while it runs: the response is the outcome, and the destination is
    // returned to how it was.
    let cancelled = agent.send("cancel_clone", json!({"operationId": "op1"}));
    agent.fill_until(id);
    agent.fill_until(cancelled);
    let response = agent.responses.remove(&id).unwrap();
    assert_eq!(response["result"]["outcome"], "cancelled", "{response}");
    assert_eq!(response["result"]["disk"]["state"], "nothing", "{response}");
    assert!(!destination.exists(), "the destination was left behind");
    let pid: u32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !is_gone(pid) {
        assert!(Instant::now() < deadline, "stand-in Git is still running");
        thread::sleep(Duration::from_millis(20));
    }
    // Cancelling it again names nothing: the operation is over.
    assert_eq!(
        agent.error("cancel_clone", json!({"operationId": "op1"}))["data"]["code"],
        "unknown_operation"
    );
    agent.finish();
}

#[test]
fn a_clone_refused_before_it_runs_is_a_call_error_and_writes_nothing() {
    let temp = TempDir::new("refused");
    let mut agent = agent_with(&temp, &temp.path("git-never"));
    let parent = temp.path("dest").to_string_lossy().into_owned();
    // A plan Git cannot be given is refused at the boundary, with its stable code.
    for (folder, url) in [
        ("../escape", "https://h/r.git"),
        ("", "https://h/r.git"),
        ("repo", "  "),
        ("repo", "gopher://h/r"),
    ] {
        let params = json!({
            "plan": {"parent": parent, "folder": folder, "url": url},
            "operationId": "op1"
        });
        let error = agent.error("clone", params.clone());
        assert_eq!(
            error["data"]["code"], "invalid_clone_plan",
            "{params}: {error}"
        );
        // The core refused it before the id was registered, so the id is free again.
    }
    // An operation id a background request cannot carry is bad parameters.
    for operation in [String::new(), "o".repeat(129)] {
        let params = json!({
            "plan": {"parent": parent, "folder": "repo", "url": "https://h/r.git"},
            "operationId": operation
        });
        let error = agent.error("clone", params.clone());
        assert_eq!(error["code"], -32602, "{error}");
        assert_eq!(
            error["message"], "operationId must be 1 to 128 bytes",
            "{error}"
        );
    }
    // Nothing ran: no destination, and not even the parent was created.
    assert!(!temp.path("dest").exists());
    agent.finish();
}

/// A key pair made with the real `ssh-keygen`; the `type base64` public line.
fn keypair(directory: &Path, name: &str) -> String {
    fs::create_dir_all(directory).unwrap();
    let output = Command::new("ssh-keygen")
        .args(["-t", "ed25519", "-N", "", "-C", name, "-f"])
        .arg(directory.join(name))
        .output()
        .unwrap();
    assert!(output.status.success(), "ssh-keygen: {output:?}");
    fs::read_to_string(directory.join(format!("{name}.pub")))
        .unwrap()
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The fingerprint `ssh-keygen` prints for a `type base64` line.
fn fingerprint(public_key: &str) -> String {
    let mut child = Command::new("ssh-keygen")
        .args(["-E", "sha256", "-lf", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(public_key.as_bytes()).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "ssh-keygen -lf: {output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    text.split_whitespace()
        .find(|word| word.starts_with("SHA256:"))
        .unwrap_or_else(|| panic!("no fingerprint in {text:?}"))
        .to_owned()
}

const SSH_HOST: &str = "git.example.invalid";
const SSH_PORT: u16 = 2222;

/// The agent of a disposable HOME whose `ssh -G` names its own `known_hosts`,
/// whose server presents `presented`, and whose `git` only records that it ran.
struct Ssh {
    agent: Agent,
    home: PathBuf,
    marker: PathBuf,
}

impl Ssh {
    fn new(temp: &TempDir, known: &[String], presented: &[String]) -> Self {
        let home = temp.dir("home");
        let ssh_dir = home.join(".ssh");
        fs::create_dir_all(&ssh_dir).unwrap();
        let known_hosts = ssh_dir.join("known_hosts");
        fs::write(&known_hosts, known.concat()).unwrap();
        let globals = temp.path("system_known_hosts");
        fs::write(&globals, "").unwrap();
        let config = temp.path("ssh-g.txt");
        fs::write(
            &config,
            format!(
                "hostname {SSH_HOST}\n\
                 fingerprinthash SHA256\n\
                 hashknownhosts no\n\
                 globalknownhostsfile {}\n\
                 userknownhostsfile {}\n",
                globals.display(),
                known_hosts.display()
            ),
        )
        .unwrap();
        let tools = temp.dir("bin");
        // `ssh -G -p <port> <host>` prints the disposable configuration.
        write_executable(
            &tools.join("ssh"),
            &format!(
                "port=22\nprev=\n\
                 for arg in \"$@\"; do\n\
                 \x20 [ \"$prev\" = -p ] && port=$arg\n\
                 \x20 prev=$arg\n\
                 done\n\
                 cat '{}'\n\
                 echo \"port $port\"",
                config.display()
            ),
        );
        let scanned = temp.path("keyscan.txt");
        fs::write(&scanned, presented.concat()).unwrap();
        write_executable(
            &tools.join("ssh-keyscan"),
            &format!("cat '{}'", scanned.display()),
        );
        // The real `ssh-keygen` for fingerprints and known_hosts lookups.
        fs::create_dir_all(&tools).unwrap();
        let keygen = Command::new("sh")
            .args(["-c", "command -v ssh-keygen"])
            .output()
            .unwrap();
        let keygen = String::from_utf8(keygen.stdout).unwrap().trim().to_owned();
        std::os::unix::fs::symlink(keygen, tools.join("ssh-keygen")).unwrap();
        let marker = temp.path("git-ran");
        write_executable(
            &tools.join("git"),
            &format!(
                "for arg in \"$@\"; do\n\
                   [ \"$arg\" = --version ] && exit 0\n\
                   [ \"$arg\" = config ] && exit 1\n\
                 done\n\
                 touch '{}'\n\
                 exit 1",
                marker.display()
            ),
        );
        let mut command = Command::new(AGENT);
        command.env("PATH", path_with(&tools)).env("HOME", &home);
        Self {
            agent: Agent::spawn_command(command),
            home,
            marker,
        }
    }

    fn user_known_hosts(&self) -> PathBuf {
        self.home.join(".ssh").join("known_hosts")
    }
}

fn presented_line(host: &str, public_key: &str) -> String {
    format!("{host} {public_key}\n")
}

fn known_hosts_line(host: &str, port: u16, public_key: &str) -> String {
    format!("[{host}]:{port} {public_key}\n")
}

fn ssh_plan(temp: &TempDir) -> Value {
    plan(
        temp,
        &format!("ssh://git@{SSH_HOST}:{SSH_PORT}/owner/repo.git"),
        "repo",
    )
}

#[test]
fn an_unknown_host_key_is_reported_and_accepting_writes_only_that_home() {
    let temp = TempDir::new("hostkey");
    fs::create_dir_all(temp.path("dest")).unwrap();
    let host_key = keypair(&temp.dir("keys"), "host");
    let mut ssh = Ssh::new(&temp, &[], &[presented_line(SSH_HOST, &host_key)]);

    let id = ssh.agent.send("clone", ssh_plan(&temp));
    ssh.agent.fill_until(id);
    let response = ssh.agent.responses.remove(&id).unwrap();
    let report = &response["result"];
    assert_eq!(report["outcome"], "hostKeyRequired", "{response}");
    assert_eq!(report["report"]["host"], SSH_HOST);
    assert_eq!(report["report"]["port"], SSH_PORT);
    assert_eq!(report["report"]["state"], "unknown");
    assert_eq!(
        report["report"]["keys"],
        json!([{ "keyType": "ssh-ed25519", "fingerprintSha256": fingerprint(&host_key) }])
    );
    assert_eq!(
        report["report"]["knownHosts"]["display"],
        ssh.user_known_hosts().to_string_lossy().as_ref()
    );
    assert_eq!(fs::read_to_string(ssh.user_known_hosts()).unwrap(), "");
    assert!(!ssh.marker.exists(), "git ran for an unknown host key");
    assert!(!temp.path("dest/repo").exists());

    // Accepting the key the report showed writes it, in this environment's own
    // `known_hosts` and nowhere else.
    let accepted = ssh.agent.result(
        "accept_host_key",
        json!({
            "host": report["report"]["host"],
            "port": report["report"]["port"],
            "keyType": "ssh-ed25519",
            "fingerprintSha256": fingerprint(&host_key),
        }),
    );
    assert_eq!(
        accepted["outcome"], "written",
        "not written in this home: {accepted}"
    );
    assert_eq!(
        accepted["path"]["display"],
        ssh.user_known_hosts().to_string_lossy().as_ref()
    );
    let written = fs::read_to_string(ssh.user_known_hosts()).unwrap();
    assert!(
        written.starts_with(&format!("[{SSH_HOST}]:{SSH_PORT} ssh-ed25519 ")),
        "{written}"
    );
    assert_eq!(written.lines().count(), 1);
    // Accepting the same key again writes nothing.
    assert_eq!(
        ssh.agent.result(
            "accept_host_key",
            json!({
                "host": SSH_HOST,
                "port": SSH_PORT,
                "keyType": "ssh-ed25519",
                "fingerprintSha256": fingerprint(&host_key),
            }),
        )["outcome"],
        "alreadyKnown"
    );
    assert_eq!(fs::read_to_string(ssh.user_known_hosts()).unwrap(), written);

    // A fingerprint the server does not present now is refused and writes nothing.
    let refused = ssh.agent.result(
        "accept_host_key",
        json!({
            "host": SSH_HOST,
            "port": SSH_PORT,
            "keyType": "ssh-ed25519",
            "fingerprintSha256": "SHA256:not-the-key-you-saw",
        }),
    );
    assert_eq!(refused["outcome"], "refused", "{refused}");
    assert_eq!(refused["code"], "clone_host_key_fingerprint_mismatch");
    assert_eq!(fs::read_to_string(ssh.user_known_hosts()).unwrap(), written);
    ssh.agent.finish();
}

#[test]
fn a_changed_host_key_is_never_acceptable_and_the_trust_store_is_untouched() {
    let temp = TempDir::new("changed");
    fs::create_dir_all(temp.path("dest")).unwrap();
    let keys = temp.dir("keys");
    let known = keypair(&keys, "known");
    let changed = keypair(&keys, "changed");
    let mut ssh = Ssh::new(
        &temp,
        &[known_hosts_line(SSH_HOST, SSH_PORT, &known)],
        &[presented_line(SSH_HOST, &changed)],
    );
    let before = fs::read_to_string(ssh.user_known_hosts()).unwrap();

    let id = ssh.agent.send("clone", ssh_plan(&temp));
    ssh.agent.fill_until(id);
    let response = ssh.agent.responses.remove(&id).unwrap();
    let report = &response["result"];
    assert_eq!(report["outcome"], "hostKeyChanged", "{response}");
    assert_eq!(report["report"]["state"], "changed");
    assert_eq!(
        report["report"]["keys"][0]["fingerprintSha256"],
        fingerprint(&changed)
    );
    assert!(!ssh.marker.exists(), "git ran for a changed host key");

    let refused = ssh.agent.result(
        "accept_host_key",
        json!({
            "host": SSH_HOST,
            "port": SSH_PORT,
            "keyType": "ssh-ed25519",
            "fingerprintSha256": fingerprint(&changed),
        }),
    );
    assert_eq!(refused["outcome"], "refused", "{refused}");
    assert_eq!(refused["code"], "clone_host_key_changed");
    assert_eq!(fs::read_to_string(ssh.user_known_hosts()).unwrap(), before);
    ssh.agent.finish();
}

#[test]
fn a_host_key_on_a_host_that_would_be_read_as_an_option_names_no_remote() {
    let temp = TempDir::new("option");
    let mut ssh = Ssh::new(&temp, &[], &[]);
    // The host and port become arguments of this environment's own tools, so a host
    // that would be read as an option is refused before anything runs.
    let refused = ssh.agent.error(
        "accept_host_key",
        json!({
            "host": "-oProxyCommand=touch /tmp/pwned",
            "port": 22,
            "keyType": "ssh-ed25519",
            "fingerprintSha256": "SHA256:presented",
        }),
    );
    assert_eq!(refused["data"]["code"], "invalid_clone_plan", "{refused}");
    assert_eq!(fs::read_to_string(ssh.user_known_hosts()).unwrap(), "");
    ssh.agent.finish();
}

#[test]
fn a_path_state_tells_a_file_from_a_missing_folder_and_writes_nothing() {
    let temp = TempDir::new("probe");
    let directory = temp.dir("a folder");
    let file = temp.path("a file");
    fs::write(&file, "not a repository\n").unwrap();
    let mut agent = Agent::spawn();
    for (path, state) in [
        (directory.as_path(), "directory"),
        (file.as_path(), "file"),
        (temp.path("gone").as_path(), "missing"),
    ] {
        let answer = agent.result("path_state", json!({"path": path.to_string_lossy()}));
        assert_eq!(answer, json!(state), "{}", path.display());
    }
    // A relative path is not one the agent can read, and the call says so.
    assert_eq!(
        agent.error("path_state", json!({"path": "relative/path"}))["data"]["code"],
        "invalid_path"
    );
    assert!(fs::symlink_metadata(&file).unwrap().is_file());
    agent.finish();
}

#[test]
fn the_write_methods_are_the_clone_and_the_host_key_and_nothing_else() {
    let mut agent = Agent::spawn();
    for method in [
        "stage",
        "unstage",
        "checkout",
        "fetch",
        "push",
        "add",
        "write_file",
        "known_hosts",
        "clone_all",
    ] {
        let error = agent.error(method, json!({}));
        assert_eq!(error["code"], -32601, "{method}: {error}");
    }
    // The methods this protocol adds exist; what they refuse is their parameters:
    // named fields only, no extras, no positional arguments.
    for method in ["clone", "cancel_clone", "accept_host_key", "path_state"] {
        let error = agent.error(method, json!({}));
        assert_eq!(error["code"], -32602, "{method}: {error}");
        let error = agent.error(method, json!([]));
        assert_eq!(error["code"], -32602, "{method}: {error}");
        let error = agent.error(method, json!({"unknownField": true}));
        assert_eq!(error["code"], -32602, "{method}: {error}");
    }
    for (params, reason) in [
        (
            json!({"plan": {"parent": "/tmp", "folder": "repo", "url": "https://h/r"}, "operationId": "op1", "extra": 1}),
            "clone",
        ),
        (
            json!({"operationId": "op1", "operation_id": "op1"}),
            "cancel_clone",
        ),
        (
            json!({"host": "h", "port": 22, "keyType": "ssh-ed25519", "fingerprintSha256": "SHA256:x", "user": "git"}),
            "accept_host_key",
        ),
    ] {
        let error = agent.error(reason, params.clone());
        assert_eq!(error["code"], -32602, "{params}: {error}");
    }

    agent.finish();
}

//! The clone write path against real Git in disposable directories (T6).
//!
//! The sources are disposable repositories cloned through a local path and a
//! `file://` URL; the `file://` transport is the one that prints the pack
//! protocol's progress, because a plain local path clone hardlinks and prints
//! nothing. No test here reaches the network.
// Test helpers sit outside `#[test]` functions, where clippy.toml does not apply.
#![allow(clippy::unwrap_used)]

use evolgit_git::{
    CancelToken, CloneError, CloneEvent, CloneOutcome, ClonePhase, ClonePlan, ClonePlanError,
    CloneRunner, CloneStatus, DestinationAfter,
};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs};

/// Points every Git these tests run at an empty user and system configuration,
/// so the machine running the tests decides nothing.
fn isolate_git_config() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        for (name, _) in env::vars_os() {
            if name
                .to_ascii_uppercase()
                .as_encoded_bytes()
                .starts_with(b"GIT_")
            {
                env::remove_var(name);
            }
        }
        let no_home = env::temp_dir().join("evolgit-clone-tests-no-home");
        env::set_var("HOME", &no_home);
        env::set_var("USERPROFILE", &no_home);
        env::set_var("XDG_CONFIG_HOME", no_home.join("xdg"));
        env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        env::set_var(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        );
    });
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        isolate_git_config();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "evolgit-clone-{}-{nonce}-{sequence}",
            process::id()
        ));
        fs::create_dir(&path).unwrap_or_else(|error| panic!("create {path:?}: {error}"));
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            assert!(std::thread::panicking(), "temporary clone cleanup: {error}");
        }
    }
}

fn git_output(cwd: &Path, args: &[&str]) -> process::Output {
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
        .args(args)
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .output()
        .unwrap_or_else(|error| panic!("run git {args:?}: {error}"))
}

fn git(cwd: &Path, args: &[&str]) {
    let output = git_output(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git_text(cwd: &Path, args: &[&str]) -> String {
    let output = git_output(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap_or_else(|error| panic!("git {args:?} printed non-UTF-8: {error}"))
        .trim_end()
        .to_owned()
}

/// A repository with two commits and a delta, so a `file://` clone reports
/// every phase Git prints.
fn source_repo(root: &Path) -> PathBuf {
    git(root, &["init", "--template=", "-b", "main", "source"]);
    let repo = root.join("source");
    for (key, value) in [
        ("user.name", "Example User"),
        ("user.email", "user@example.invalid"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
    ] {
        git(&repo, &["config", key, value]);
    }
    for number in 1..=20 {
        fs::write(
            repo.join(format!("f{number}.txt")),
            format!("line {number}\n"),
        )
        .unwrap();
    }
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "base"]);
    fs::write(repo.join("f1.txt"), "changed\n").unwrap();
    git(&repo, &["commit", "-am", "second"]);
    repo
}

fn plan_for(source: &Path, parent: &Path, folder: &str) -> ClonePlan {
    ClonePlan::new(source.to_str().unwrap(), parent, folder)
        .unwrap_or_else(|error| panic!("plan for {}: {error}", source.display()))
}

fn run(plan: &ClonePlan) -> CloneOutcome {
    CloneRunner::new()
        .clone(plan, &CancelToken::new(), |_| {})
        .unwrap_or_else(|error| panic!("clone {plan:?}: {error}"))
}

#[test]
fn clones_a_local_path_into_a_folder_it_creates() {
    let temp = TempDir::new();
    let source = source_repo(&temp.0);
    // Two levels of parent do not exist yet.
    let parent = temp.0.join("dest").join("nested");
    let plan = plan_for(&source, &parent, "clone");

    let outcome = run(&plan);

    assert_eq!(outcome.status, CloneStatus::Cloned);
    assert_eq!(outcome.disk, DestinationAfter::Cloned);
    assert_eq!(outcome.destination, parent.join("clone"));
    assert_eq!(outcome.plan, plan);
    assert!(!outcome.cancel_incomplete);
    let clone = parent.join("clone");
    assert!(
        clone.join(".git").is_dir(),
        "no clone at {}",
        clone.display()
    );
    assert_eq!(
        git_text(&clone, &["rev-parse", "HEAD"]),
        git_text(&source, &["rev-parse", "HEAD"])
    );
    assert_eq!(git_text(&clone, &["status", "--porcelain"]), "");
    assert_eq!(
        fs::read_to_string(clone.join("f20.txt")).unwrap(),
        "line 20\n"
    );
}

#[test]
fn reports_the_progress_phases_of_a_file_url_clone() {
    let temp = TempDir::new();
    let source = source_repo(&temp.0);
    let url = format!(
        "file://{}",
        source
            .to_str()
            .unwrap_or_else(|| panic!("non-UTF-8 temp path {}", source.display()))
    );
    let plan = ClonePlan::new(&url, &temp.0, "clone").unwrap();
    let mut events = Vec::new();

    let outcome = CloneRunner::new()
        .clone(&plan, &CancelToken::new(), |event| events.push(event))
        .unwrap();

    assert_eq!(outcome.status, CloneStatus::Cloned);
    let phases: Vec<ClonePhase> = outcome.phases.iter().map(|update| update.phase).collect();
    assert!(phases.contains(&ClonePhase::Counting), "{phases:?}");
    assert!(phases.contains(&ClonePhase::Compressing), "{phases:?}");
    assert!(phases.contains(&ClonePhase::Receiving), "{phases:?}");
    assert!(phases.contains(&ClonePhase::ResolvingDeltas), "{phases:?}");
    // The log keeps the latest update per phase, so it stays bounded.
    for (at, update) in outcome.phases.iter().enumerate() {
        assert!(
            !outcome.phases[..at]
                .iter()
                .any(|seen| seen.phase == update.phase),
            "{:?} is logged twice",
            update.phase
        );
    }
    let receiving = outcome
        .phases
        .iter()
        .find(|update| update.phase == ClonePhase::Receiving)
        .unwrap();
    assert_eq!(receiving.percent, 100);
    assert!(matches!(receiving.items, Some((done, total)) if done == total && done > 0));
    // Phases arrived while Git ran, not only in the final log.
    assert!(events.iter().any(
        |event| matches!(event, CloneEvent::Phase(update) if update.phase == ClonePhase::Receiving)
    ));
    assert!(events
        .iter()
        .any(|event| matches!(event, CloneEvent::Output(_))));
    assert!(!outcome.output.truncated);
    let stderr = String::from_utf8_lossy(&outcome.output.stderr);
    assert!(stderr.contains("Cloning into"), "{stderr}");
}

#[test]
fn clones_into_a_pre_existing_empty_folder() {
    let temp = TempDir::new();
    let source = source_repo(&temp.0);
    let destination = temp.0.join("dest");
    fs::create_dir(&destination).unwrap();
    let plan = plan_for(&source, &temp.0, "dest");

    let outcome = run(&plan);

    assert_eq!(outcome.status, CloneStatus::Cloned);
    assert_eq!(outcome.destination, destination);
    assert!(destination.join(".git").is_dir());
}

#[test]
fn clones_through_git_daemon_when_it_is_available() {
    // The `git://` transport end to end, as S5 names it. Nothing leaves the
    // machine: the daemon listens on 127.0.0.1 only.
    let temp = TempDir::new();
    let source = source_repo(&temp.0);
    let Some(daemon) = start_daemon(&temp.0) else {
        eprintln!("git daemon is not available here: the git:// clone is not verified");
        return;
    };
    let port = daemon.port;
    let plan = ClonePlan::new(
        format!("git://127.0.0.1:{port}/source"),
        temp.0.join("dest"),
        "clone",
    )
    .unwrap();

    let outcome = CloneRunner::new()
        .clone(&plan, &CancelToken::new(), |_| {})
        .unwrap();
    drop(daemon);

    assert_eq!(outcome.status, CloneStatus::Cloned, "{:?}", outcome.output);
    assert_eq!(outcome.disk, DestinationAfter::Cloned);
    let clone = temp.0.join("dest").join("clone");
    assert!(
        clone.join(".git").is_dir(),
        "no clone at {}",
        clone.display()
    );
    assert_eq!(
        git_text(&clone, &["rev-parse", "HEAD"]),
        git_text(&source, &["rev-parse", "HEAD"])
    );
}

/// Whatever ends the test above, a panic included, the daemon of this harness is
/// gone when it does: nothing of it is left serving that base path on this machine.
/// Nine `git-daemon` processes of this test survived their runs on 2026-12-11, some
/// for 17 hours, re-parented to the user's init.
#[cfg(target_os = "linux")]
#[test]
fn the_daemon_of_this_harness_does_not_outlive_its_test() {
    use std::net::TcpStream;
    use std::time::{Duration, Instant};

    let temp = TempDir::new();
    source_repo(&temp.0);
    let base = format!("--base-path={}", temp.0.display());
    let Some(daemon) = start_daemon(&temp.0) else {
        eprintln!("git daemon is not available here: the daemon lifetime is not verified");
        return;
    };
    let pgid = daemon.child.id();

    // Keep an idle connection open until its worker has been observed and cleanup
    // has run. The readiness connection closes too soon to exercise this reliably.
    let connection = TcpStream::connect(("127.0.0.1", daemon.port)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let running = processes_running(&base, None);
        if running
            .iter()
            .any(|process| process.split_whitespace().any(|arg| arg == "--serve"))
        {
            break;
        }
        assert!(Instant::now() < deadline, "no --serve worker: {running:?}");
        std::thread::sleep(Duration::from_millis(20));
    }

    // A daemon with a longer base path must not count as a survivor.
    let other_base = temp.0.join("other daemon");
    fs::create_dir(&other_base).unwrap();
    let other = start_daemon(&other_base).unwrap();
    drop(daemon);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let left = processes_running(&base, Some(pgid));
        if left.is_empty() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the daemon outlived its test: {left:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(connection);
    drop(other);
}

/// The `git-daemon` program of this machine's Git, or `None` when it has none. This
/// is the daemon program itself and not `git daemon`: that starts `git-daemon` as a
/// child, so killing `git` leaves the child serving, re-parented to the user's init.
fn git_daemon_program() -> Option<PathBuf> {
    let exec_path = Command::new("git").arg("--exec-path").output().ok()?;
    if !exec_path.status.success() {
        return None;
    }
    let directory = String::from_utf8(exec_path.stdout).ok()?;
    let program =
        Path::new(directory.trim()).join(format!("git-daemon{}", std::env::consts::EXE_SUFFIX));
    program.is_file().then_some(program)
}

/// A `git daemon` serving `root` on a free loopback port, or `None` when this
/// machine has none to start. It is usable once a connection is accepted, it writes
/// nowhere but its own socket. On Unix, `Drop` stops the daemon and its workers.
fn start_daemon(root: &Path) -> Option<Daemon> {
    let program = git_daemon_program()?;
    let port = free_port()?;
    let mut command = Command::new(program);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command
        .args([
            "--reuseaddr",
            "--export-all",
            "--listen=127.0.0.1",
            &format!("--port={port}"),
            &format!("--base-path={}", root.display()),
        ])
        .stdin(process::Stdio::null())
        .stdout(process::Stdio::null())
        .stderr(process::Stdio::null())
        .spawn()
        .ok()?;
    let deadline = SystemTime::now() + std::time::Duration::from_secs(10);
    while std::time::SystemTime::now() < deadline {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Some(Daemon { child, port });
        }
        // A daemon that already exited will not start listening either.
        if matches!(child.try_wait(), Ok(Some(_))) {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(Daemon { child, port });
    None
}

struct Daemon {
    child: process::Child,
    port: u16,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // The listener's PID is the process group ID. Signal the group before
        // reaping the listener so its per-connection workers are stopped too.
        #[cfg(unix)]
        let killed = Command::new("kill")
            .args(["-s", "KILL", "--"])
            .arg(format!("-{}", self.child.id()))
            .stdin(process::Stdio::null())
            .stdout(process::Stdio::null())
            .stderr(process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        #[cfg(not(unix))]
        let killed = false;
        if !killed {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

/// A port the kernel just accepted a connection on, so it is free now.
fn free_port() -> Option<u16> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?;
    Some(listener.local_addr().ok()?.port())
}

/// From Linux's `/proc`, live members of `pgid` or daemons with the exact base-path
/// argument, as `pid: command line`. Zombies cannot serve or hold pipes open.
#[cfg(target_os = "linux")]
fn processes_running(base_path: &str, pgid: Option<u32>) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir("/proc").unwrap().flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // `pid (comm) state ppid pgrp ...`; comm can itself contain parentheses.
        let Some((comm, fields)) = stat.rsplit_once(')') else {
            continue;
        };
        let mut fields = fields.split_whitespace();
        if matches!(fields.next(), None | Some("Z" | "X")) {
            continue;
        }
        let in_group = pgid
            .is_some_and(|pgid| fields.nth(1).and_then(|field| field.parse().ok()) == Some(pgid));
        if !in_group && !comm.ends_with(" (git-daemon") {
            continue;
        }
        let cmdline = fs::read(entry.path().join("cmdline")).unwrap_or_default();
        if in_group
            || cmdline
                .split(|&byte| byte == 0)
                .any(|arg| arg == base_path.as_bytes())
        {
            let command = String::from_utf8_lossy(&cmdline).replace('\0', " ");
            found.push(format!("{pid}: {}", command.trim_end()));
        }
    }
    found
}

#[test]
fn refuses_a_destination_that_is_not_an_empty_directory() {
    let temp = TempDir::new();
    let source = source_repo(&temp.0);
    let destination = temp.0.join("dest");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("mine.txt"), "keep\n").unwrap();
    let plan = plan_for(&source, &temp.0, "dest");

    match CloneRunner::new().clone(&plan, &CancelToken::new(), |_| {}) {
        Err(CloneError::Plan(ClonePlanError::DestinationExists { path })) => {
            assert_eq!(path, destination);
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    // Nothing was overwritten and nothing was added.
    assert_eq!(
        fs::read_to_string(destination.join("mine.txt")).unwrap(),
        "keep\n"
    );
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);

    // A file where the folder would go is refused the same way.
    fs::write(temp.0.join("file"), "not a folder\n").unwrap();
    let at_a_file = plan_for(&source, &temp.0, "file");
    assert!(matches!(
        CloneRunner::new().clone(&at_a_file, &CancelToken::new(), |_| {}),
        Err(CloneError::Plan(ClonePlanError::DestinationExists { .. }))
    ));
    assert_eq!(
        fs::read_to_string(temp.0.join("file")).unwrap(),
        "not a folder\n"
    );
}

#[test]
fn refuses_a_parent_that_cannot_be_created() {
    let temp = TempDir::new();
    let source = source_repo(&temp.0);
    // A file where the parent folder would have to be.
    fs::write(temp.0.join("file"), "not a folder\n").unwrap();
    let plan = plan_for(&source, &temp.0.join("file").join("nested"), "repo");

    assert!(
        matches!(
            CloneRunner::new().clone(&plan, &CancelToken::new(), |_| {}),
            Err(CloneError::Destination { .. })
        ),
        "a parent that cannot be created must be a typed destination error"
    );
    assert_eq!(
        fs::read_to_string(temp.0.join("file")).unwrap(),
        "not a folder\n"
    );
}

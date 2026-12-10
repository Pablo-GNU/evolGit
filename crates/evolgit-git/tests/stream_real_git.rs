//! Streaming and Cancel for the commit write path with real hooks (T2).
//!
//! Hooks are shell scripts, so these tests run on Unix only; they are Linux
//! evidence, not Windows or WSL proof.
#![cfg(unix)]
// Test helpers sit outside `#[test]` functions, where clippy.toml does not apply.
#![allow(clippy::unwrap_used)]

use evolgit_git::{
    CancelToken, CommitMode, CommitOutcome, CommitPlan, CommitRunner, CommitStatus, OutputChunk,
    OutputStream,
};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, fs, thread};

/// Points every Git these tests run (the fixtures and the runner under test)
/// at an empty user and system configuration, so the machine running the tests
/// decides nothing. Runs before the first Git process.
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
        let no_home = env::temp_dir().join("evolgit-git-tests-no-home");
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
            "evolgit-stream-{}-{nonce}-{sequence}",
            process::id()
        ));
        fs::create_dir(&path).unwrap_or_else(|error| panic!("create {path:?}: {error}"));
        Self(path)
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
        .unwrap()
        .trim_end()
        .to_owned()
}

/// A repository with one commit and one staged file, configured locally so the
/// developer's global Git configuration cannot change the outcome.
fn repo_with_staged_file(root: &Path) -> PathBuf {
    git(root, &["init", "--template=", "-b", "main", "main repo"]);
    let repo = root.join("main repo");
    let hooks = repo.join(".git").join("hooks");
    fs::create_dir(&hooks).unwrap();
    for (key, value) in [
        ("user.name", "Example User"),
        ("user.email", "user@example.invalid"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", hooks.to_str().unwrap()),
    ] {
        git(&repo, &["config", key, value]);
    }
    fs::write(repo.join("tracked.txt"), "base\n").unwrap();
    git(&repo, &["add", "tracked.txt"]);
    git(&repo, &["commit", "-m", "base"]);
    fs::write(repo.join("one.txt"), "1\n").unwrap();
    git(&repo, &["add", "one.txt"]);
    repo
}

fn hook(repo: &Path, name: &str, body: &str) {
    let path = repo.join(".git").join("hooks").join(name);
    write_executable(&path, body);
}

/// Writes an executable shell script and returns only once the kernel accepts
/// exec'ing it. A fork in another test thread can hold the write fd open until
/// its own exec, and exec then fails with ETXTBSY. The script exits at once when
/// `EVOLGIT_WARMUP` is set; it is run that way until the exec succeeds, which
/// proves no writer is left, and nothing opens it for writing afterwards.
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
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Ok(_) => return,
            Err(error) => panic!("run {path:?}: {error}"),
        }
    }
    panic!("{path:?} is still busy for writing after 10 s");
}

fn plan(message: &str) -> CommitPlan {
    CommitPlan {
        message: message.into(),
        ..CommitPlan::default()
    }
}

fn head(repo: &Path) -> String {
    git_text(repo, &["rev-parse", "HEAD"])
}

fn text(chunk: &OutputChunk) -> String {
    String::from_utf8_lossy(&chunk.bytes).into_owned()
}

fn run(
    repo: &Path,
    plan: &CommitPlan,
    cancel: &CancelToken,
    on_output: impl FnMut(OutputChunk),
) -> CommitOutcome {
    CommitRunner::new()
        .commit(repo, plan, cancel, on_output)
        .unwrap_or_else(|error| panic!("commit: {error}"))
}

fn pid_of(file: &Path) -> u32 {
    fs::read_to_string(file)
        .unwrap_or_else(|error| panic!("read {file:?}: {error}"))
        .trim()
        .parse()
        .unwrap()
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

fn assert_gone(pid: u32, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !is_gone(pid) {
        assert!(
            Instant::now() < deadline,
            "{what} (pid {pid}) is still running"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_runner_sees_no_global_or_system_git_configuration() {
    let temp = TempDir::new();
    git(
        &temp.0,
        &["init", "--template=", "-b", "main", "bare config"],
    );
    let repo = temp.0.join("bare config");
    // No identity in the repository, and Git may not guess one: only a
    // global or system configuration could supply it.
    git(&repo, &["config", "user.useConfigOnly", "true"]);
    fs::write(repo.join("one.txt"), "1\n").unwrap();
    git(&repo, &["add", "one.txt"]);
    let outcome = run(
        &repo,
        &plan("needs an identity"),
        &CancelToken::new(),
        |_| {},
    );
    assert!(
        matches!(outcome.status, CommitStatus::Failed { .. }),
        "{:?}",
        outcome.status
    );
}

#[test]
fn hook_output_is_delivered_in_order_while_the_hook_runs() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    // The hook cannot go on until the callback has seen its first line (it
    // waits, bounded, for `ack`), so no timing is involved: output that is
    // only delivered at the end would leave the hook without an ack.
    hook(
        &repo,
        "pre-commit",
        "echo one\n\
         n=0; while [ ! -e .git/ack ] && [ $n -lt 400 ]; do sleep 0.05; n=$((n+1)); done\n\
         [ -e .git/ack ] && touch .git/hook-saw-ack\n\
         echo two >&2\n\
         echo three",
    );
    let ack = repo.join(".git").join("ack");
    let mut chunks = Vec::new();

    let outcome = run(&repo, &plan("streamed"), &CancelToken::new(), |chunk| {
        if text(&chunk).contains("one") {
            fs::write(&ack, "").unwrap();
        }
        chunks.push(chunk);
    });

    assert_eq!(outcome.status, CommitStatus::Committed);
    assert!(
        repo.join(".git").join("hook-saw-ack").exists(),
        "the first line was not delivered while the hook was running"
    );
    // Git sends a commit hook's stdout to its own stderr, in hook order. How the
    // bytes are split into chunks is up to the pipe, so only the order is pinned.
    let stderr: String = chunks
        .iter()
        .filter(|chunk| chunk.stream == OutputStream::Stderr)
        .map(text)
        .collect();
    assert_eq!(stderr, "one\ntwo\nthree\n");
    assert_eq!(outcome.output.stderr, b"one\ntwo\nthree\n");
    // Git's own summary is on stdout, after the hook output began.
    let summary = chunks.iter().position(|c| c.stream == OutputStream::Stdout);
    assert!(summary.is_some_and(|at| at >= 1), "{chunks:?}");
    assert!(String::from_utf8_lossy(&outcome.output.stdout).contains("streamed"));
    assert!(!outcome.output.truncated);
}

#[test]
fn hooks_run_in_the_callers_locale() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(
        &repo,
        "pre-commit",
        "printf '%s|%s' \"${LANG-unset}\" \"${LC_ALL-unset}\" >&2",
    );
    let seen = |name: &str| env::var(name).unwrap_or_else(|_| "unset".into());
    let expected = format!("{}|{}", seen("LANG"), seen("LC_ALL"));

    let outcome = run(&repo, &plan("locale"), &CancelToken::new(), |_| {});

    assert_eq!(outcome.status, CommitStatus::Committed);
    assert_eq!(String::from_utf8_lossy(&outcome.output.stderr), expected);
}

#[test]
fn a_failing_hook_reports_its_output_and_creates_no_commit() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(&repo, "pre-commit", "echo 'lint failed' >&2\nexit 3");
    let before = head(&repo);

    let outcome = run(&repo, &plan("blocked"), &CancelToken::new(), |_| {});

    assert_eq!(outcome.status, CommitStatus::Failed { code: Some(1) });
    assert!(String::from_utf8_lossy(&outcome.output.stderr).contains("lint failed"));
    assert_eq!(head(&repo), before);
    assert_eq!(
        git_text(&repo, &["diff", "--cached", "--name-only"]),
        "one.txt"
    );
}

#[test]
fn a_hook_waiting_for_input_sees_end_of_file_and_the_message_does_not_leak() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    // Known limit: this proves stdin only. A hook that opens /dev/tty reaches
    // the terminal this app was started from, because the child cannot get a
    // new session without `unsafe` (forbidden here); it then waits until Cancel.
    let body = "if read line; then echo \"got: $line\" >&2; else echo eof >&2; fi";
    hook(&repo, "pre-commit", body);
    hook(&repo, "commit-msg", body);

    let outcome = run(&repo, &plan("private message"), &CancelToken::new(), |_| {});

    assert_eq!(outcome.status, CommitStatus::Committed);
    assert_eq!(outcome.output.stderr, b"eof\neof\n");
}

#[test]
fn retained_output_is_a_tail_while_every_byte_is_delivered_and_stdin_does_not_deadlock() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(
        &repo,
        "pre-commit",
        "head -c 1048576 /dev/zero | tr '\\0' a >&2\necho END >&2",
    );
    // A 1 MiB message is written while the hook fills the pipes.
    let message = format!("big\n\n{}", "y".repeat(1024 * 1024));
    let mut delivered = 0;

    let outcome = CommitRunner::new()
        .with_retained_limit(1000)
        .commit(&repo, &plan(&message), &CancelToken::new(), |chunk| {
            if chunk.stream == OutputStream::Stderr {
                delivered += chunk.bytes.len();
            }
        })
        .unwrap();

    assert_eq!(outcome.status, CommitStatus::Committed);
    assert_eq!(delivered, 1024 * 1024 + 4);
    assert_eq!(outcome.output.stderr.len(), 1000);
    assert!(outcome.output.stderr.ends_with(b"aaaEND\n"));
    assert!(outcome.output.truncated);
}

#[test]
fn a_background_child_holding_the_pipes_does_not_hold_the_commit() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    // The child outlives the commit by far: if the commit waited for the pipes
    // to close it would not return while the child is alive.
    hook(&repo, "post-commit", "sleep 60 &\necho $! > .git/child.pid");

    let outcome = run(
        &repo,
        &plan("with a lingering child"),
        &CancelToken::new(),
        |_| {},
    );

    assert_eq!(outcome.status, CommitStatus::Committed);
    let child = pid_of(&repo.join(".git").join("child.pid"));
    assert!(
        !is_gone(child),
        "the commit returned only after the child ended"
    );
    // Clean up: the child is not Git's to stop once the commit has returned.
    Command::new("kill")
        .arg(child.to_string())
        .status()
        .unwrap();
    assert_gone(child, "lingering child");
}

#[test]
fn a_hook_that_edits_files_leaves_them_unstaged() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(&repo, "pre-commit", "echo 'edited by hook' >> tracked.txt");

    let outcome = run(&repo, &plan("hook edits"), &CancelToken::new(), |_| {});

    assert_eq!(outcome.status, CommitStatus::Committed);
    assert_eq!(
        git_text(&repo, &["show", "--name-only", "--format=", "HEAD"]),
        "one.txt"
    );
    assert_eq!(
        git_text(&repo, &["status", "--porcelain"]),
        " M tracked.txt"
    );
}

#[test]
fn a_commit_msg_hook_that_rewrites_the_message_wins_on_amend() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(
        &repo,
        "commit-msg",
        "printf 'rewritten by hook\\n' > \"$1\"",
    );
    let amend = CommitPlan {
        mode: CommitMode::Amend,
        ..plan("typed by the user")
    };

    let outcome = run(&repo, &amend, &CancelToken::new(), |_| {});

    assert_eq!(outcome.status, CommitStatus::Committed);
    assert_eq!(
        git_text(&repo, &["log", "-1", "--format=%B"]),
        "rewritten by hook"
    );
    assert_eq!(git_text(&repo, &["rev-list", "--count", "HEAD"]), "1");
}

#[test]
fn cancel_stops_the_hook_and_its_children_and_creates_no_commit() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(
        &repo,
        "pre-commit",
        "echo $$ > .git/hook.pid\nsleep 20 &\necho $! > .git/child.pid\n\
         setsid sh -c 'echo $$ > .git/setsid.pid; exec sleep 20' &\nsleep 0.2\necho started\nwait",
    );
    let before = head(&repo);
    let cancel = CancelToken::new();
    let began = Instant::now();

    let outcome = run(&repo, &plan("never"), &cancel, |chunk| {
        if text(&chunk).contains("started") {
            cancel.cancel();
        }
    });

    assert_eq!(outcome.status, CommitStatus::Cancelled);
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    let git_dir = repo.join(".git");
    assert_gone(pid_of(&git_dir.join("hook.pid")), "hook script");
    assert_gone(pid_of(&git_dir.join("child.pid")), "hook child");
    assert_gone(
        pid_of(&git_dir.join("setsid.pid")),
        "worker in its own session",
    );
    assert_eq!(head(&repo), before);
    assert_eq!(
        git_text(&repo, &["diff", "--cached", "--name-only"]),
        "one.txt"
    );
    // Git removes its own lock on SIGTERM; EvolGit never deletes it.
    assert!(!git_dir.join("index.lock").exists());
}

#[test]
fn cancel_kills_a_hook_that_ignores_termination() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(
        &repo,
        "pre-commit",
        "trap '' TERM\necho $$ > .git/hook.pid\nsleep 20 &\necho $! > .git/child.pid\n\
         echo started\nwait",
    );
    let before = head(&repo);
    let cancel = CancelToken::new();

    let outcome = run(&repo, &plan("never"), &cancel, |chunk| {
        if text(&chunk).contains("started") {
            cancel.cancel();
        }
    });

    assert_eq!(outcome.status, CommitStatus::Cancelled);
    assert_gone(pid_of(&repo.join(".git").join("hook.pid")), "hook script");
    assert_gone(pid_of(&repo.join(".git").join("child.pid")), "hook child");
    assert_eq!(head(&repo), before);
}

#[test]
fn cancel_escalates_to_kill_when_git_itself_ignores_termination() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    // A stand-in Git that ignores SIGTERM and spawns a child.
    let fake = temp.0.join("fake-git");
    let (pid_file, child_file) = (temp.0.join("fake.pid"), temp.0.join("fake-child.pid"));
    write_executable(
        &fake,
        &format!(
            "trap '' TERM\necho $$ > {}\nsleep 20 &\necho $! > {}\necho started\nwait",
            pid_file.display(),
            child_file.display()
        ),
    );
    let cancel = CancelToken::new();
    let began = Instant::now();

    let outcome = CommitRunner::new()
        .with_program(fake)
        .commit(&repo, &plan("never"), &cancel, |chunk| {
            if text(&chunk).contains("started") {
                cancel.cancel();
            }
        })
        .unwrap();

    assert_eq!(outcome.status, CommitStatus::Cancelled);
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    assert_gone(pid_of(&pid_file), "stand-in Git");
    assert_gone(pid_of(&child_file), "its child");
}

#[test]
fn a_reword_whose_hook_changes_the_tree_is_not_reported_as_committed() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(
        &repo,
        "pre-commit",
        "echo hook >> tracked.txt\ngit add tracked.txt",
    );
    let tree = git_text(&repo, &["rev-parse", "HEAD^{tree}"]);
    let reword = CommitPlan {
        mode: CommitMode::Reword,
        ..plan("reworded")
    };

    let outcome = run(&repo, &reword, &CancelToken::new(), |_| {});

    assert_ne!(git_text(&repo, &["rev-parse", "HEAD^{tree}"]), tree);
    assert_eq!(
        outcome.status,
        CommitStatus::RewordChangedTree {
            new_head: head(&repo)
        }
    );
}

#[test]
fn a_missing_kill_helper_is_an_incomplete_cancel() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(&repo, "pre-commit", "sleep 20 &\necho started\nwait");
    let cancel = CancelToken::new();

    let outcome = CommitRunner::new()
        .with_kill_program(temp.0.join("no-kill"))
        .commit(&repo, &plan("never"), &cancel, |_| cancel.cancel())
        .unwrap();

    assert_eq!(outcome.status, CommitStatus::CancelIncomplete);
}

#[test]
fn cancel_during_the_drain_kills_a_background_worker() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(
        &repo,
        "post-commit",
        "(while :; do echo tick >&2; sleep 0.05; done) &\necho $! > .git/child.pid",
    );
    let (cancel, began, mut chunks) = (CancelToken::new(), Instant::now(), 0);

    let outcome = run(&repo, &plan("done"), &cancel, |_| {
        chunks += 1;
        if chunks == 30 {
            cancel.cancel();
        }
    });

    assert_eq!(outcome.status, CommitStatus::Committed);
    assert!(!outcome.cancel_incomplete);
    assert!(
        began.elapsed() < Duration::from_secs(4),
        "{:?}",
        began.elapsed()
    );
    assert_gone(
        pid_of(&repo.join(".git").join("child.pid")),
        "background worker",
    );
}

#[test]
fn cancel_during_the_drain_without_a_kill_helper_reports_survivors_but_keeps_the_commit() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(
        &repo,
        "post-commit",
        "(while :; do echo tick >&2; sleep 0.05; done) &",
    );
    let (cancel, began, mut chunks) = (CancelToken::new(), Instant::now(), 0);

    let outcome = CommitRunner::new()
        .with_kill_program(temp.0.join("no-kill"))
        .commit(&repo, &plan("done"), &cancel, |_| {
            chunks += 1;
            if chunks == 30 {
                cancel.cancel();
            }
        })
        .unwrap();

    assert_eq!(outcome.status, CommitStatus::Committed);
    assert!(outcome.cancel_incomplete);
    // The drain stays bounded even though the worker keeps writing.
    assert!(
        began.elapsed() < Duration::from_secs(9),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn a_slow_consumer_still_receives_every_queued_chunk() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(
        &repo,
        "pre-commit",
        "head -c 614400 /dev/zero | tr '\\0' a >&2",
    );
    let mut delivered = 0;

    let outcome = CommitRunner::new()
        .with_retained_limit(1 << 20)
        .commit(&repo, &plan("slow"), &CancelToken::new(), |chunk| {
            thread::sleep(Duration::from_millis(80));
            delivered += chunk.bytes.len() * usize::from(chunk.stream == OutputStream::Stderr);
        })
        .unwrap();

    assert_eq!(outcome.status, CommitStatus::Committed);
    assert_eq!((delivered, outcome.output.truncated), (614_400, false));
}

#[test]
fn cancel_before_the_start_runs_nothing() {
    let temp = TempDir::new();
    let repo = repo_with_staged_file(&temp.0);
    hook(&repo, "pre-commit", "touch .git/hook-ran");
    let before = head(&repo);
    let cancel = CancelToken::new();
    cancel.cancel();

    let outcome = run(&repo, &plan("never"), &cancel, |_| {});

    assert_eq!(outcome.status, CommitStatus::Cancelled);
    assert_eq!(head(&repo), before);
    assert!(!repo.join(".git").join("hook-ran").exists());
}

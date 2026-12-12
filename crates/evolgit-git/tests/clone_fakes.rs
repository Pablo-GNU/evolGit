//! The clone write path with stand-in tools: Stop, host keys, failure kinds and
//! the child's environment (T6).
//!
//! GitHub's and a server's own stderr cannot be asked for on demand, and a
//! clone that is stopped mid-transfer needs a source that neither races the
//! test nor downloads anything, so the cases here run a stand-in `git` (and,
//! for the host-key cases, stand-in `ssh` tools) written by the test. The
//! fingerprints themselves come from the real `ssh-keygen`, as in
//! `ssh_host_keys_real_tools.rs`.
//!
//! The scripts are POSIX shell scripts, so this file is Unix-only: it is Linux
//! evidence, not Windows or WSL proof.
#![cfg(unix)]
// Test helpers sit outside `#[test]` functions, where clippy.toml does not apply.
#![allow(clippy::unwrap_used)]

use evolgit_git::{
    CancelToken, CloneEvent, CloneFailure, ClonePhase, ClonePlan, CloneRunner, CloneStatus,
    DestinationAfter, HostKeyState, SshHostKeys, SshTools,
};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, fs, process, thread};

// ---------------------------------------------------------------- fixtures

/// A disposable directory with its own home and bin directories.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "evolgit-clone-{}-{nonce}-{sequence}",
            process::id()
        ));
        fs::create_dir_all(path.join("home")).unwrap();
        fs::create_dir_all(path.join("bin with spaces")).unwrap();
        Self(path)
    }

    fn home(&self) -> PathBuf {
        self.0.join("home")
    }

    fn bin(&self) -> PathBuf {
        self.0.join("bin with spaces")
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            assert!(std::thread::panicking(), "temporary clone cleanup: {error}");
        }
    }
}

/// Writes an executable script and returns only once the kernel accepts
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
                thread::sleep(Duration::from_millis(25));
            }
            Ok(_) => return,
            Err(error) => panic!("run {path:?}: {error}"),
        }
    }
    panic!("{path:?} is still busy for writing after 10 s");
}

/// A stand-in Git that runs `body` instead of cloning.
fn fake_git(dir: &TempDir, name: &str, body: &str) -> PathBuf {
    let program = dir.bin().join(name);
    write_executable(
        &program,
        &format!("case \"$*\" in *' config --'*) exit 1;; esac\n{body}"),
    );
    program
}

/// A stand-in Git that marks the clone plan's destination with the files a
/// half-received clone leaves behind, prints one progress line and then waits
/// for Cancel. The destination is the last argument; `-C <parent>` is the
/// third from the end, so the script finds the folder the same way Git does.
fn slow_git(dir: &TempDir, pid_file: &Path) -> PathBuf {
    fake_git(
        dir,
        "git-slow",
        &format!(
            "parent=''\n\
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
             echo 'Receiving objects:  10% (1/10), 1.00 KiB | 1.00 MiB/s' >&2\n\
             sleep 20",
            pid_file.display()
        ),
    )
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

// -------------------------------------------------- SSH host-key stand-ins

/// A stand-in `ssh` that prints the `-G` output of a disposable environment and
/// the port it was given, as the real `ssh -G` does with `-p`.
fn fake_ssh(dir: &TempDir, config: &Path) -> PathBuf {
    let program = dir.bin().join("ssh");
    write_executable(
        &program,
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
    program
}

/// A stand-in `ssh-keyscan` that prints recorded `hostspec type blob` lines.
fn fake_keyscan(dir: &TempDir, lines: &[String]) -> PathBuf {
    let file = dir.path("keyscan-output.txt");
    fs::write(&file, lines.concat()).unwrap();
    let program = dir.bin().join("ssh-keyscan");
    write_executable(&program, &format!("cat '{}'", file.display()));
    program
}

/// The user `known_hosts` of the disposable home, created empty.
fn user_known_hosts(dir: &TempDir) -> PathBuf {
    let path = dir.home().join(".ssh").join("known_hosts");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "").unwrap();
    path
}

/// The `ssh -G` output of a disposable environment, in the shape OpenSSH 10.2
/// printed here: the canonical name and the paths of the test's own files.
fn ssh_config(dir: &TempDir, hostname: &str, known_hosts: &Path) -> PathBuf {
    let globals = dir.path("system_known_hosts");
    fs::write(&globals, "").unwrap();
    let file = dir.path("ssh-g.txt");
    let text = format!(
        "hostname {hostname}\n\
         canonicalizehostname false\n\
         fingerprinthash SHA256\n\
         hashknownhosts no\n\
         globalknownhostsfile {}\n\
         userknownhostsfile {}\n",
        globals.display(),
        known_hosts.display()
    );
    fs::write(&file, text).unwrap();
    file
}

/// A disposable ed25519 key pair; returns the `type base64` public line.
fn keypair(dir: &Path, name: &str) -> String {
    fs::create_dir_all(dir).unwrap();
    let output = Command::new("ssh-keygen")
        .args(["-t", "ed25519", "-N", "", "-C", name, "-f"])
        .arg(dir.join(name))
        .output()
        .unwrap_or_else(|error| panic!("run ssh-keygen: {error}"));
    assert!(output.status.success(), "ssh-keygen: {output:?}");
    fs::read_to_string(dir.join(format!("{name}.pub")))
        .unwrap()
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The host-key inspector under test, with the stand-ins of a `TempDir`.
fn inspector(dir: &TempDir) -> SshHostKeys {
    SshHostKeys::new()
        .with_home(dir.home())
        .with_timeout(Duration::from_secs(10))
        .with_tools(SshTools {
            keyscan: dir.bin().join("ssh-keyscan"),
            keygen: PathBuf::from("ssh-keygen"),
            ssh: dir.bin().join("ssh"),
        })
}

/// An environment whose `known_hosts` holds `lines` and whose server presents
/// `presented`, plus the inspector that reads both.
fn ssh_environment(dir: &TempDir, known_hosts: &[String], presented: &[String]) -> SshHostKeys {
    let host = "git.example.invalid";
    let file = user_known_hosts(dir);
    fs::write(&file, known_hosts.concat()).unwrap();
    let config = ssh_config(dir, host, &file);
    let _ssh = fake_ssh(dir, &config);
    let _keyscan = fake_keyscan(dir, presented);
    inspector(dir)
}

fn ssh_plan(dir: &TempDir, folder: &str) -> ClonePlan {
    ClonePlan::new(
        "ssh://git@git.example.invalid:2222/owner/repo.git",
        dir.path("dest"),
        folder,
    )
    .unwrap()
}

fn presented_line(public_key: &str) -> String {
    format!("git.example.invalid {public_key}\n")
}

/// A `known_hosts` line for the host and port of [`ssh_plan`]: `ssh` spells a
/// non-default port as `[host]:port`.
fn known_hosts_line(public_key: &str) -> String {
    format!("[git.example.invalid]:2222 {public_key}\n")
}

// ------------------------------------------------------------------- Stop

#[test]
fn stop_removes_the_folder_this_clone_created() {
    let temp = TempDir::new();
    let pid_file = temp.path("git.pid");
    let runner = CloneRunner::new().with_program(slow_git(&temp, &pid_file));
    let plan = ClonePlan::new(
        "https://git.example.invalid/owner/repo.git",
        temp.path("dest"),
        "repo",
    )
    .unwrap();
    let cancel = CancelToken::new();
    let began = Instant::now();

    let outcome = runner
        .clone(&plan, &cancel, |event| {
            if let CloneEvent::Phase(update) = event {
                if update.phase == ClonePhase::Receiving {
                    cancel.cancel();
                }
            }
        })
        .unwrap();

    assert_eq!(outcome.status, CloneStatus::Cancelled);
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    assert!(!outcome.cancel_incomplete);
    assert_gone(pid_of(&pid_file), "stand-in Git");
    // The half-received clone is gone, with the folder this clone created.
    assert_eq!(outcome.disk, DestinationAfter::Nothing);
    assert!(
        !outcome.destination.exists(),
        "{} was left behind",
        outcome.destination.display()
    );
}

#[test]
fn stop_keeps_a_pre_existing_empty_folder_empty() {
    let temp = TempDir::new();
    let pid_file = temp.path("git.pid");
    let runner = CloneRunner::new().with_program(slow_git(&temp, &pid_file));
    let destination = temp.0.join("repo");
    fs::create_dir(&destination).unwrap();
    let plan = ClonePlan::new(
        "https://git.example.invalid/owner/repo.git",
        &temp.0,
        "repo",
    )
    .unwrap();
    let cancel = CancelToken::new();

    let outcome = runner
        .clone(&plan, &cancel, |event| {
            if let CloneEvent::Phase(update) = event {
                if update.phase == ClonePhase::Receiving {
                    cancel.cancel();
                }
            }
        })
        .unwrap();

    assert_eq!(outcome.status, CloneStatus::Cancelled);
    assert_gone(pid_of(&pid_file), "stand-in Git");
    // The folder existed before: it survives, emptied of the partial clone.
    assert_eq!(outcome.disk, DestinationAfter::EmptyDirectory);
    assert!(
        destination.is_dir(),
        "the folder that existed before is gone"
    );
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
}

#[test]
fn a_cancel_before_the_start_runs_nothing() {
    let temp = TempDir::new();
    let marker = temp.path("git-ran");
    let runner = CloneRunner::new().with_program(fake_git(
        &temp,
        "git-marker",
        &format!(
            "mkdir -p \"$(dirname '{}')\"\ntouch '{}'",
            marker.display(),
            marker.display()
        ),
    ));
    let plan = ClonePlan::new(
        "https://git.example.invalid/owner/repo.git",
        temp.path("dest"),
        "repo",
    )
    .unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();

    let outcome = runner.clone(&plan, &cancel, |_| {}).unwrap();

    assert_eq!(outcome.status, CloneStatus::Cancelled);
    assert_eq!(outcome.disk, DestinationAfter::Nothing);
    assert!(!marker.exists(), "Git ran after a cancel");
    assert!(!outcome.destination.exists());
}

// -------------------------------------------------------------- host keys

#[test]
fn an_unknown_host_key_is_reported_without_running_git() {
    let temp = TempDir::new();
    let host_key = keypair(&temp.path("keys"), "host");
    let inspector = ssh_environment(&temp, &[], &[presented_line(&host_key)]);
    let marker = temp.path("git-ran");
    let runner = CloneRunner::new()
        .with_program(fake_git(
            &temp,
            "git-marker",
            &format!("touch '{}'", marker.display()),
        ))
        .with_host_keys(inspector);
    let plan = ssh_plan(&temp, "repo");

    let outcome = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();

    match outcome.status {
        CloneStatus::HostKeyRequired { report } => {
            assert_eq!(report.state, HostKeyState::Unknown);
            assert_eq!(report.host, "git.example.invalid");
            assert_eq!(report.port, 2222);
            assert_eq!(report.keys.len(), 1);
            assert_eq!(report.keys[0].key_type, "ssh-ed25519");
            assert_eq!(
                report.keys[0].fingerprint_sha256,
                fingerprint(&host_key),
                "the report carries the fingerprint the screen shows"
            );
        }
        other => panic!("expected an unknown host key, got {other:?}"),
    }
    assert_eq!(outcome.disk, DestinationAfter::Nothing);
    assert_eq!(outcome.phases, []);
    assert!(!marker.exists(), "git clone ran for an unknown host key");
    assert!(!outcome.destination.exists());
}

#[test]
fn a_changed_host_key_is_reported_and_never_cloned() {
    let temp = TempDir::new();
    let known = keypair(&temp.path("keys"), "known");
    let presented = keypair(&temp.path("keys"), "presented");
    let inspector = ssh_environment(
        &temp,
        &[known_hosts_line(&known)],
        &[presented_line(&presented)],
    );
    let marker = temp.path("git-ran");
    let runner = CloneRunner::new()
        .with_program(fake_git(
            &temp,
            "git-marker",
            &format!("touch '{}'", marker.display()),
        ))
        .with_host_keys(inspector);
    let plan = ssh_plan(&temp, "repo");

    let outcome = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();

    match outcome.status {
        CloneStatus::HostKeyChanged { report } => {
            assert_eq!(report.state, HostKeyState::Changed);
            assert_eq!(report.keys[0].fingerprint_sha256, fingerprint(&presented));
        }
        other => panic!("expected a changed host key, got {other:?}"),
    }
    assert!(!marker.exists(), "git clone ran for a changed host key");
    assert!(!outcome.destination.exists());
}

// --------------------------------------------------------- failure kinds

#[test]
fn a_failed_clone_reports_the_kind_git_printed_and_keeps_the_inputs() {
    for (name, stderr, expected) in [
        (
            "auth",
            "fatal: could not read Username for 'https://git.example.invalid': \
             terminal prompts disabled",
            CloneFailure::Authentication,
        ),
        (
            "not-found",
            "remote: Repository not found.\n\
             fatal: repository 'https://git.example.invalid/owner/repo.git/' not found",
            CloneFailure::NotFound,
        ),
        (
            "destination",
            "fatal: destination path 'repo' already exists and is not an empty directory.",
            CloneFailure::DestinationExists,
        ),
        (
            "host-key",
            "Host key verification failed.\nfatal: Could not read from remote repository.",
            CloneFailure::HostKey,
        ),
        (
            "network",
            "fatal: unable to access 'https://git.example.invalid/owner/repo.git/': \
             Could not resolve host: git.example.invalid",
            CloneFailure::Network,
        ),
        (
            "other",
            "fatal: something else entirely",
            CloneFailure::Other,
        ),
    ] {
        let temp = TempDir::new();
        let message = temp.path("stderr.txt");
        fs::write(&message, format!("{stderr}\n")).unwrap();
        let runner = CloneRunner::new().with_program(fake_git(
            &temp,
            "git-failing",
            &format!("cat '{}' >&2\nexit 128", message.display()),
        ));
        let plan = ClonePlan::new(
            "https://git.example.invalid/owner/repo.git",
            temp.path("dest"),
            "repo",
        )
        .unwrap();

        let outcome = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();

        assert_eq!(
            outcome.status,
            CloneStatus::Failed {
                failure: expected,
                code: Some(128)
            },
            "{name}"
        );
        // The inputs travel back with the result, so nothing must be retyped.
        assert_eq!(outcome.plan, plan, "{name}");
        assert_eq!(
            outcome.destination,
            temp.path("dest").join("repo"),
            "{name}"
        );
        assert!(
            String::from_utf8_lossy(&outcome.output.stderr)
                .contains(stderr.split('\n').next().unwrap()),
            "{name}"
        );
        assert_eq!(outcome.disk, DestinationAfter::Nothing, "{name}");
    }
}

#[test]
fn github_missing_credentials_only_hide_access_for_plain_github_https() {
    let dir = TempDir::new();
    let stderr = "fatal: unable to get password from user\n";
    let runner = CloneRunner::new().with_program(fake_git(
        &dir,
        "git-auth",
        &format!("printf '%s' '{stderr}' >&2; exit 128"),
    ));
    for (url, failure) in [
        ("https://github.com/owner/repo.git", CloneFailure::NotFound),
        (
            "https://git.example.invalid/owner/repo.git",
            CloneFailure::Authentication,
        ),
        (
            "http://github.com/owner/repo.git",
            CloneFailure::Authentication,
        ),
        (
            "https://owner@github.com/owner/repo.git",
            CloneFailure::Authentication,
        ),
        (
            "https://github.com:443/owner/repo.git",
            CloneFailure::Authentication,
        ),
        (
            "https://github.com:2222/owner/repo.git",
            CloneFailure::Authentication,
        ),
        (
            "https://github.com@other.example.invalid/owner/repo.git",
            CloneFailure::Authentication,
        ),
    ] {
        let plan = ClonePlan::new(url, dir.path("dest"), "repo").unwrap();
        let outcome = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();
        assert_eq!(
            outcome.status,
            CloneStatus::Failed {
                failure,
                code: Some(128)
            },
            "{url}"
        );
        assert_eq!(outcome.output.stdout, b"", "{url}");
        assert_eq!(outcome.output.stderr, stderr.as_bytes(), "{url}");
        assert_eq!(outcome.plan, plan);
        assert_eq!(outcome.disk, DestinationAfter::Nothing);
        assert!(!plan.destination().exists());
    }
}

#[test]
fn a_failed_clone_removes_what_it_left_behind() {
    let temp = TempDir::new();
    // The destination is the last argument, inside the `-C` parent.
    let runner = CloneRunner::new().with_program(fake_git(
        &temp,
        "git-half",
        "parent=''\n\
         prev=''\n\
         for arg in \"$@\"; do\n\
         \x20 [ \"$prev\" = \"-C\" ] && parent=$arg\n\
         \x20 prev=$arg\n\
         \x20 last=$arg\n\
         done\n\
         dest=\"$parent/$last\"\n\
         mkdir -p \"$dest\"\n\
         echo half > \"$dest/partial.txt\"\n\
         echo 'fatal: early EOF' >&2\n\
         exit 128",
    ));
    let parent = temp.path("dest");
    let plan = ClonePlan::new(
        "https://git.example.invalid/owner/repo.git",
        &parent,
        "repo",
    )
    .unwrap();

    let outcome = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();

    assert_eq!(
        outcome.status,
        CloneStatus::Failed {
            failure: CloneFailure::Other,
            code: Some(128)
        }
    );
    assert_eq!(outcome.disk, DestinationAfter::Nothing);
    assert!(!parent.join("repo").exists());
}

#[test]
fn a_failed_clone_removes_the_links_it_finds_and_leaves_what_they_point_at() {
    // Cleanup removes exactly what the clone put in the destination, for a
    // destination this clone created and for one that existed empty.
    for existed_before in [false, true] {
        let temp = TempDir::new();
        // What a link inside the destination points at: outside it, and it must
        // survive cleanup untouched.
        let outside = temp.path("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep.txt"), "keep\n").unwrap();
        let runner = CloneRunner::new().with_program(fake_git(
            &temp,
            "git-link",
            &format!(
                "parent=''\n\
                 prev=''\n\
                 for arg in \"$@\"; do\n\
                 \x20 [ \"$prev\" = \"-C\" ] && parent=$arg\n\
                 \x20 prev=$arg\n\
                 \x20 last=$arg\n\
                 done\n\
                 dest=\"$parent/$last\"\n\
                 mkdir -p \"$dest\"\n\
                 ln -s '{}' \"$dest/link\"\n\
                 echo 'fatal: early EOF' >&2\n\
                 exit 128",
                outside.display()
            ),
        ));
        let destination = temp.path("dest").join("repo");
        if existed_before {
            fs::create_dir_all(&destination).unwrap();
        }
        let plan = ClonePlan::new(
            "https://git.example.invalid/owner/repo.git",
            temp.path("dest"),
            "repo",
        )
        .unwrap();

        let outcome = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();

        assert_eq!(
            outcome.status,
            CloneStatus::Failed {
                failure: CloneFailure::Other,
                code: Some(128)
            },
            "existed before: {existed_before}"
        );
        // The link went away as a link and the folder it pointed at is intact.
        assert_eq!(
            fs::read_to_string(outside.join("keep.txt")).unwrap(),
            "keep\n",
            "existed before: {existed_before}"
        );
        assert!(
            fs::symlink_metadata(destination.join("link")).is_err(),
            "the link inside the destination was left: {existed_before}"
        );
        if existed_before {
            assert_eq!(outcome.disk, DestinationAfter::EmptyDirectory);
            assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
        } else {
            assert_eq!(outcome.disk, DestinationAfter::Nothing);
            assert!(!destination.exists());
        }
    }
}

#[test]
fn the_retained_output_is_capped() {
    let temp = TempDir::new();
    let runner = CloneRunner::new()
        .with_retained_limit(1024)
        .with_program(fake_git(
            &temp,
            "git-chatty",
            "i=0\n\
             while [ $i -lt 1400 ]; do\n\
             \x20 echo 'xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx' >&2\n\
             \x20 i=$((i+1))\n\
             done\n\
             exit 128",
        ));
    let plan = ClonePlan::new(
        "https://git.example.invalid/owner/repo.git",
        temp.path("dest"),
        "repo",
    )
    .unwrap();

    let outcome = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();

    assert!(outcome.output.truncated);
    assert!(outcome.output.stderr.len() <= 1024);
}

// ------------------------------------------------------------ environment

#[test]
fn the_child_gets_no_prompts_and_the_locale_its_text_is_parsed_in() {
    let temp = TempDir::new();
    let dump = temp.path("env.txt");
    let program = fake_git(
        &temp,
        "git-env",
        &format!(
            "printf '%s\\n' \"$@\"\nfor key in GIT_TERMINAL_PROMPT LC_ALL LANG GCM_INTERACTIVE; do\n\
               printf '%s=%s\\n' \"$key\" \"$(printenv \"$key\")\"\n\
             done > '{}'\nexit 128",
            dump.display()
        ),
    );
    let runner = CloneRunner::new().with_program(program.clone());
    let plan = ClonePlan::new(
        "https://git.example.invalid/owner/repo.git",
        temp.path("dest"),
        "repo",
    )
    .unwrap();

    let outcome = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();
    assert_eq!(
        outcome.status,
        CloneStatus::Failed {
            failure: CloneFailure::Other,
            code: Some(128)
        }
    );
    let argv = String::from_utf8_lossy(&outcome.output.stdout);
    assert!(
        argv.contains("-c\ncredential.interactive=never\n"),
        "{argv}"
    );
    assert!(outcome.output.stderr.is_empty());
    assert!(!plan.destination().exists());
    let env = fs::read_to_string(&dump).unwrap();
    assert!(
        env.lines().any(|line| line == "GCM_INTERACTIVE=never"),
        "{env}"
    );
    assert!(env.contains("GIT_TERMINAL_PROMPT=0"), "{env}");
    assert!(env.contains("LC_ALL=C"), "{env}");
    assert!(env.contains("LANG=C"), "{env}");
}

#[test]
fn an_ssh_clone_asks_ssh_not_to_prompt_unless_the_user_set_their_own_command() {
    let temp = TempDir::new();
    let host_key = keypair(&temp.path("keys"), "host");
    let inspector = ssh_environment(
        &temp,
        &[known_hosts_line(&host_key)],
        &[presented_line(&host_key)],
    );
    let dump = temp.path("env.txt");
    let expected = format!(
        "'{}' -o BatchMode=yes -o StrictHostKeyChecking=yes -o UpdateHostKeys=no",
        temp.bin().join("ssh").display()
    );
    let program = fake_git(
        &temp,
        "git-env",
        &format!(
            "printf '%s\\n' \"GIT_TERMINAL_PROMPT=$GIT_TERMINAL_PROMPT\" > '{}'\n\
             if [ \"$GIT_SSH_COMMAND\" = \"{}\" ]; then echo managed >> '{}'; fi\nexit 128",
            dump.display(),
            expected,
            dump.display()
        ),
    );
    let runner = CloneRunner::new()
        .with_program(program)
        .with_host_keys(inspector);
    let plan = ssh_plan(&temp, "repo");

    let _ = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();
    let env = fs::read_to_string(&dump).unwrap();
    let own_command = env::var_os("GIT_SSH_COMMAND").is_some() || env::var_os("GIT_SSH").is_some();
    assert_eq!(
        env,
        if own_command {
            "GIT_TERMINAL_PROMPT=0\n"
        } else {
            "GIT_TERMINAL_PROMPT=0\nmanaged\n"
        }
    );
}

/// The SHA-256 fingerprint the real `ssh-keygen` reports for a `type base64` line.
fn fingerprint(public_key: &str) -> String {
    let mut child = Command::new("ssh-keygen")
        .args(["-E", "sha256", "-lf", "-"])
        .stdin(process::Stdio::piped())
        .stdout(process::Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("run ssh-keygen -lf: {error}"));
    {
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(public_key.as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "ssh-keygen -lf: {output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    text.split_whitespace()
        .find(|word| word.starts_with("SHA256:"))
        .unwrap_or_else(|| panic!("no fingerprint in {text:?}"))
        .to_owned()
}

#[test]
fn a_cleanup_that_cannot_remove_what_git_left_reports_the_leftover_path() {
    let temp = TempDir::new();
    let parent = temp.path("dest");
    fs::create_dir(&parent).unwrap();
    // The stand-in Git leaves a partial folder and makes the parent folder
    // impossible to change, as an immutable or permission-protected folder
    // would. The destination itself did not exist before.
    let runner = CloneRunner::new().with_program(fake_git(
        &temp,
        "git-locked",
        "parent=''\n\
         prev=''\n\
         for arg in \"$@\"; do\n\
         \x20 [ \"$prev\" = \"-C\" ] && parent=$arg\n\
         \x20 prev=$arg\n\
         \x20 last=$arg\n\
         done\n\
         dest=\"$parent/$last\"\n\
         mkdir -p \"$dest\"\n\
         echo half > \"$dest/partial.txt\"\n\
         chmod 500 \"$parent\"\n\
         echo 'fatal: early EOF' >&2\n\
         exit 128",
    ));
    let plan = ClonePlan::new(
        "https://git.example.invalid/owner/repo.git",
        &parent,
        "repo",
    )
    .unwrap();

    let outcome = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();

    // A user that ignores file modes (root) cannot be refused by the kernel.
    let enforced = fs::File::create(parent.join("probe")).is_err();
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        outcome.status,
        CloneStatus::Failed {
            failure: CloneFailure::Other,
            code: Some(128)
        }
    );
    if !enforced {
        assert_eq!(outcome.disk, DestinationAfter::Nothing);
        return;
    }
    // The removal emptied the folder and then failed on the folder itself,
    // because removing it needs write access to the locked parent: what is left
    // is that empty folder, and the outcome says why.
    match &outcome.disk {
        DestinationAfter::Partial {
            entries,
            cleanup_error,
        } => {
            assert_eq!(*entries, 0);
            assert!(
                cleanup_error.contains("ermission denied"),
                "{cleanup_error}"
            );
        }
        other => panic!("expected a reported leftover, got {other:?}"),
    }
    // The leftover path is the destination the outcome names, and it is there.
    assert_eq!(outcome.destination, parent.join("repo"));
    assert!(outcome.destination.is_dir());
    assert_eq!(fs::read_dir(&outcome.destination).unwrap().count(), 0);
}

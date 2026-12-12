//! The `T15` probes, kept as tests (`S5`, `S10`): a clone from a local file URL and
//! from a `git daemon`, a destination that is not empty, a stopped clone, subfolder
//! and worktree resolution, closing a tab, and the SSH host-key flow. Each one goes
//! through the IPC handlers and names behaviour that exists today; none of them
//! reads the app's internals, and none writes the real `~/.ssh` (the host-key probes
//! use a disposable HOME). This is NOT Windows or WSL proof.
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    io::Read,
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use super::{
    clone::{accept_host_key, cancel_clone},
    clone_tests::{
        fingerprint, finish, keypair, known_hosts_line, marker_git, presented_line, slow_git,
        ssh_url, Fixture, SSH_HOST, SSH_PORT,
    },
    dto::{
        AcceptHostKeyDto, CloneEventDto, CloneFinalDto, DestinationAfterDto, HostKeyStateDto,
        LocationCheckStateDto, OpenOutcomeDto, SshKeyDto,
    },
    handlers::{check_location, close_repository, list_worktrees, open_repository, AppState},
    tests::{assert_code, git, git_output, path_string, TempDir},
};

const TIMEOUT: Duration = Duration::from_secs(30);
const DAEMON_READY_TIMEOUT: Duration = Duration::from_secs(20);

/// Every path and file under `root`, with the bytes of each file, in one sorted
/// list: two manifests are equal only when nothing was added, removed or rewritten.
/// A symlink records what it points at, never what it points to.
fn manifest(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, directory: &Path, entries: &mut Vec<(String, Vec<u8>)>) {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let relative = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let metadata = fs::symlink_metadata(&path).unwrap();
            if metadata.is_symlink() {
                let target = fs::read_link(&path).unwrap();
                entries.push((relative, target.to_string_lossy().into_owned().into_bytes()));
            } else if metadata.is_dir() {
                entries.push((format!("{relative}/"), Vec::new()));
                walk(base, &path, entries);
            } else {
                entries.push((relative, fs::read(&path).unwrap()));
            }
        }
    }
    let mut entries = Vec::new();
    walk(root, root, &mut entries);
    entries.sort();
    entries
}

/// Whether `ssh-keygen` is installed: the host-key probes are about the flow, and
/// the fingerprints and `known_hosts` lookups are that tool's own answers.
fn ssh_keygen_available() -> bool {
    Command::new("ssh-keygen")
        .args(["-?", "evolgit-probe"])
        .output()
        .is_ok()
}

/// Whether `ssh-keygen -F` finds `host` in this disposable `known_hosts`: exit 0 is
/// found, 1 is not found, and anything else is a file the tool could not read.
fn ssh_keygen_finds(host: &str, known_hosts: &Path) -> bool {
    let output = Command::new("ssh-keygen")
        .args(["-F", host, "-f"])
        .arg(known_hosts)
        .output()
        .unwrap_or_else(|error| panic!("run ssh-keygen -F: {error}"));
    match output.status.code() {
        Some(0) => true,
        Some(1) => false,
        other => panic!(
            "ssh-keygen -F {host} answered {other:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        ),
    }
}

// Keep the daemon in its own group for normal Drop. On abrupt test exit, the
// test's end of the pipe closes and the watchdog kills that same group, including
// the per-connection workers. Exec keeps the daemon's PID equal to the group ID.
// Save stdin on fd 3 because a background shell may get /dev/null as stdin.
const DAEMON_WATCHDOG: &str = r#"
exec 3<&0
(read -r unused <&3; kill -s KILL 0) &
exec 3<&-
exec "$@" </dev/null
"#;

/// A `git daemon` serving `base` on a free loopback port, stopped however the probe
/// ends, a panic included: `Drop` stops the daemon and its workers.
struct Daemon {
    child: Child,
    port: u16,
}

impl Daemon {
    /// The daemon of `base`, once it accepts a connection, or `None` when this Git
    /// has no `git-daemon` program: the probe is skipped and nothing is started.
    fn start(base: &Path) -> Option<Self> {
        let program = git_daemon_program()?;
        // A free port, taken and released before the daemon binds it.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut child = Command::new("sh")
            .args(["-c", DAEMON_WATCHDOG, "git-daemon-watchdog"])
            .arg(program)
            .process_group(0)
            .args([
                "--export-all",
                "--listen=127.0.0.1",
                &format!("--port={port}"),
                &base_path_argument(base),
                "--log-destination=none",
            ])
            // Nothing here reads the daemon's output, and nothing it writes may
            // keep a reader of this test's pipes waiting for end of file.
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        let deadline = Instant::now() + DAEMON_READY_TIMEOUT;
        loop {
            if daemon_ready(&address, deadline) {
                return Some(Self { child, port });
            }
            match child.try_wait() {
                Ok(Some(_)) => panic!("git daemon exited before it listened on {address}"),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                result => {
                    drop(Self { child, port });
                    result.unwrap();
                    panic!("git daemon did not listen on {address}");
                }
            }
        }
    }
}

// Finish the probe connection before taking any worker PID snapshot. EOF
// confirms the server side has closed its socket, so a not-yet-exec'd probe
// worker cannot appear after the held connection is opened.
fn daemon_ready(address: &SocketAddr, deadline: Instant) -> bool {
    let Ok(mut probe) = TcpStream::connect_timeout(address, Duration::from_millis(200)) else {
        return false;
    };
    let time_left = deadline.saturating_duration_since(Instant::now());
    !time_left.is_zero()
        && probe.shutdown(Shutdown::Write).is_ok()
        && probe.set_read_timeout(Some(time_left)).is_ok()
        && matches!(probe.read(&mut [0]), Ok(0))
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // The listener's PID is the process group ID. Signal the group before
        // reaping the listener so its per-connection workers are stopped too.
        let killed = Command::new("kill")
            .args(["-s", "KILL", "--"])
            .arg(format!("-{}", self.child.id()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !killed {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

/// The `--base-path` argument that names `base` on a daemon's command line.
fn base_path_argument(base: &Path) -> String {
    format!("--base-path={}", base.display())
}

/// From Linux's `/proc`, live members of `pgid` plus daemons matching `base_path`
/// if supplied: PID, whether it is a `--serve` worker, and the command line.
/// Zombies cannot serve or hold pipes open.
#[cfg(target_os = "linux")]
fn processes_running(pgid: u32, base_path: Option<&str>) -> Vec<(u32, bool, String)> {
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
        let in_group = fields.nth(1).and_then(|field| field.parse().ok()) == Some(pgid);
        let base_path = base_path.filter(|_| comm.ends_with(" (git-daemon"));
        if !in_group && base_path.is_none() {
            continue;
        }
        let cmdline = fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let has_arg = |expected: &[u8]| cmdline.split(|&byte| byte == 0).any(|arg| arg == expected);
        if in_group || base_path.is_some_and(|base| has_arg(base.as_bytes())) {
            let command = String::from_utf8_lossy(&cmdline).replace('\0', " ");
            found.push((pid, has_arg(b"--serve"), command.trim_end().to_owned()));
        }
    }
    found
}

/// The `git-daemon` program of this machine's Git, or `None` when it has none: the
/// daemon program itself and not `git daemon`, which starts `git-daemon` as a child
/// that a `kill` of `git` never reaches (2026-12-11: such a child outlived its test,
/// kept the test's stdout open and hung the run's reader for an hour).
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

/// A clone from a `file://` URL opens its own tab, and the Clone dialog's destination
/// check knows that clone — and only that clone — afterwards (`T2`, `T6`, `T14`).
#[test]
fn file_url_clone_opens_a_tab_and_already_cloned_is_only_that_clone() {
    let fixture = Fixture::new();
    // The source is a bare repository whose name ends in `.git`, so the `origin` Git
    // stores can be spelled with and without that suffix.
    let seed = fixture.source("seed");
    let upstream = fixture.temp.0.join("upstream.git");
    git(
        &fixture.temp.0,
        &[
            "clone",
            "--bare",
            "--quiet",
            &path_string(&seed),
            &path_string(&upstream),
        ],
    );
    let state = fixture.real_git_state();
    let (_, receiver) = fixture
        .start(
            &state,
            fixture.plan(&format!("file://{}", upstream.display()), "repo"),
        )
        .unwrap();
    let (_, result) = finish(&receiver);
    let CloneFinalDto::Cloned {
        repository,
        destination,
    } = &result
    else {
        panic!("not cloned: {result:?}");
    };
    let clone = fixture.parent.join("repo");
    assert_eq!(repository.root.display, path_string(&clone));
    assert_eq!(destination.display, path_string(&clone));
    assert!(clone.join(".git").is_dir(), "no .git in the clone");
    assert_eq!(
        fs::read_to_string(clone.join("tracked.txt")).unwrap(),
        "base\n"
    );

    // The clone is one tab: a second Open answers it and registers no handle.
    let again = open_repository(&state, path_string(&clone)).unwrap();
    assert_eq!(again.outcome, OpenOutcomeDto::AlreadyOpen);
    assert_eq!(again.repository.id, repository.id);
    close_repository(&state, repository.id.clone()).unwrap();

    // A destination that already holds that clone answers `alreadyCloned` with the
    // URL it was cloned from, however the `.git` and the trailing slashes are spelled.
    let origin = String::from_utf8(git_output(&clone, &["config", "remote.origin.url"]).stdout)
        .unwrap()
        .trim()
        .to_owned();
    let without_extension = origin.strip_suffix(".git").unwrap_or(&origin).to_owned();
    for url in [
        origin.clone(),
        format!("{origin}/"),
        without_extension.clone(),
        format!(" {without_extension}/ "),
    ] {
        let checked = check_location(&state, path_string(&clone), Some(url.clone())).unwrap();
        assert_eq!(
            checked.state,
            LocationCheckStateDto::AlreadyCloned,
            "{url:?}"
        );
        assert_eq!(
            checked.root.as_ref().map(|root| root.display.as_str()),
            Some(path_string(&clone).as_str()),
            "{url:?}"
        );
        assert!(checked.repository_id.is_none(), "{url:?}");
    }
    // Another repository is not that clone: the destination is ready to be cloned into.
    let other = check_location(
        &state,
        path_string(&clone),
        Some("https://git.example.invalid/owner/other.git".into()),
    )
    .unwrap();
    assert_eq!(other.state, LocationCheckStateDto::Ready);

    // A linked worktree root and a bare repository are no clone destination, even
    // when their `origin` is that URL (`F1`).
    let worktree = fixture.temp.0.join("clone-worktree");
    git(
        &clone,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "topic",
            &path_string(&worktree),
        ],
    );
    assert_eq!(
        check_location(&state, path_string(&worktree), Some(origin.clone()))
            .unwrap()
            .state,
        LocationCheckStateDto::Worktree
    );
    let bare = fixture.temp.0.join("bare.git");
    fs::create_dir(&bare).unwrap();
    git(&bare, &["init", "--quiet", "--template=", "--bare"]);
    git(&bare, &["remote", "add", "origin", &origin]);
    assert_eq!(
        check_location(&state, path_string(&bare), Some(origin))
            .unwrap()
            .state,
        LocationCheckStateDto::Ready
    );
}

/// A clone over `git://` from a daemon on this machine reaches a repository: the
/// transport of `S5`, not only a local file URL (`T6`).
#[test]
fn git_daemon_clone_reaches_a_repository() {
    let fixture = Fixture::new();
    let _source = fixture.source("served");
    let Some(daemon) = Daemon::start(&fixture.temp.0) else {
        eprintln!("skipped the Git daemon probe: this Git has no `daemon` subcommand");
        return;
    };
    let address = format!("127.0.0.1:{}", daemon.port);

    let state = fixture.real_git_state();
    let (_, receiver) = fixture
        .start(
            &state,
            fixture.plan(&format!("git://{address}/served"), "repo"),
        )
        .unwrap();
    let (_, result) = finish(&receiver);
    let CloneFinalDto::Cloned {
        repository,
        destination,
    } = &result
    else {
        panic!("not cloned from the daemon: {result:?}");
    };
    let clone = fixture.parent.join("repo");
    assert_eq!(repository.root.display, path_string(&clone));
    assert_eq!(destination.display, path_string(&clone));
    assert!(clone.join(".git").is_dir(), "no .git in the clone");
    assert_eq!(
        fs::read_to_string(clone.join("tracked.txt")).unwrap(),
        "base\n"
    );
}

/// Whatever ends it, a panic included, the daemon of this harness is gone: nothing is
/// left serving that base path, so no `git-daemon` outlives its test, keeps the test's
/// pipes open or re-parents to the user's init. On 2026-12-11 one did, and the run's
/// reader waited for end of file an hour after the probe had passed.
#[cfg(target_os = "linux")]
#[test]
fn the_daemon_of_this_harness_does_not_outlive_its_test() {
    let temp = TempDir::new();
    let base = temp.0.clone();
    let Some(daemon) = Daemon::start(&base) else {
        eprintln!("skipped the Git daemon probe: this Git has no `daemon` subcommand");
        return;
    };
    let base_path = base_path_argument(&base);
    let pgid = daemon.child.id();
    let connection = hold_daemon_connection(pgid, daemon.port);

    // A daemon with a longer base path must not count as a survivor.
    let other_base = base.join("other daemon");
    fs::create_dir(&other_base).unwrap();
    let other = Daemon::start(&other_base).unwrap();
    drop(daemon);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let left = processes_running(pgid, Some(&base_path));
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

#[cfg(target_os = "linux")]
fn hold_daemon_connection(pgid: u32, port: u16) -> TcpStream {
    let before = processes_running(pgid, None);
    let connection = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let deadline = Instant::now() + DAEMON_READY_TIMEOUT;
    loop {
        let running = processes_running(pgid, None);
        if running
            .iter()
            .any(|(pid, serve, _)| *serve && before.iter().all(|(old, _, _)| old != pid))
        {
            return connection;
        }
        assert!(
            Instant::now() < deadline,
            "no new --serve worker: {running:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// SIGINT ends the test process without running any Rust destructors.
#[cfg(target_os = "linux")]
#[test]
fn the_daemon_of_this_harness_does_not_survive_sigint() {
    use std::os::unix::process::ExitStatusExt;

    const CHILD_BASE: &str = "EVOLGIT_DAEMON_SIGINT_TEST_BASE";
    if let Some(base) = std::env::var_os(CHILD_BASE) {
        let base = PathBuf::from(base);
        let daemon = Daemon::start(&base).unwrap();
        fs::write(
            base.join("ready"),
            format!("{} {}\n", daemon.child.id(), daemon.port),
        )
        .unwrap();
        // On a parent assertion failure the pipe closes and ordinary Drop runs.
        std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink()).unwrap();
        return;
    }
    if git_daemon_program().is_none() {
        eprintln!("git daemon is not available here: SIGINT cleanup is not verified");
        return;
    }

    let temp = TempDir::new();
    let base = temp.0.clone();
    let test_name = format!(
        "{}::the_daemon_of_this_harness_does_not_survive_sigint",
        module_path!()
    );
    let test_name = test_name.split_once("::").unwrap().1;
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test_name])
        .env(CHILD_BASE, &temp.0)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + DAEMON_READY_TIMEOUT + Duration::from_secs(5);
    let (pgid, port) = loop {
        let ready = fs::read_to_string(base.join("ready"))
            .ok()
            .and_then(|ready| {
                let (pgid, port) = ready.strip_suffix('\n')?.split_once(' ')?;
                Some((pgid.parse().ok()?, port.parse().ok()?))
            });
        if let Some(ready) = ready {
            break ready;
        }
        assert_eq!(
            child.try_wait().unwrap(),
            None,
            "test child exited before readiness"
        );
        assert!(
            Instant::now() < deadline,
            "test child did not report readiness"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let _connection = hold_daemon_connection(pgid, port);

    let interrupted = Command::new("kill")
        .args(["-s", "INT", "--"])
        .arg(child.id().to_string())
        .status()
        .unwrap();
    assert!(interrupted.success());
    assert_eq!(child.wait().unwrap().signal(), Some(2));

    let base_path = base_path_argument(&base);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let left = processes_running(pgid, Some(&base_path));
        if left.is_empty() {
            break;
        }
        if Instant::now() >= deadline {
            // A failing regression test must not leave the old daemon behind.
            let cleaned = Command::new("kill")
                .args(["-s", "KILL", "--"])
                .arg(format!("-{pgid}"))
                .status();
            panic!("the daemon survived SIGINT: {left:?}; cleanup: {cleaned:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A destination that is not empty is refused before Git runs, and nothing in it is
/// touched (`S3`, `D5`).
#[test]
fn a_non_empty_destination_is_refused_before_git_runs() {
    let fixture = Fixture::new();
    let (program, marker) = marker_git(&fixture);
    let state = fixture.state(&program);
    let destination = fixture.parent.join("repo");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("keep.txt"), "keep\n").unwrap();
    fs::create_dir(destination.join("nested")).unwrap();
    fs::write(destination.join("nested").join("deep.txt"), "deep\n").unwrap();
    let before = manifest(&destination);

    let (_, receiver) = fixture
        .start(
            &state,
            fixture.plan("https://git.example.invalid/owner/repo.git", "repo"),
        )
        .unwrap();
    let (_, result) = finish(&receiver);
    let CloneFinalDto::Error { code, .. } = &result else {
        panic!("not refused: {result:?}");
    };
    assert_eq!(code, "clone_destination_not_empty");
    // Nothing ran and nothing changed: the folder is what the user had.
    assert!(
        !marker.exists(),
        "Git ran into a destination that is not empty"
    );
    assert_eq!(manifest(&destination), before);
    assert!(!destination.join(".git").exists());
}

/// A stopped clone leaves nothing behind that the app would call a repository
/// (`S5`, `D5`): the folder is gone, the location check says so, and Open refuses it.
#[test]
fn a_stopped_clone_leaves_nothing_the_app_calls_a_repository() {
    let fixture = Fixture::new();
    let pid_file = fixture.temp.0.join("git.pid");
    let state = fixture.state(&slow_git(&fixture, &pid_file));
    let (started, receiver) = fixture
        .start(
            &state,
            fixture.plan("https://git.example.invalid/owner/repo.git", "repo"),
        )
        .unwrap();
    // Running, with part of the clone already on disk.
    loop {
        match receiver.recv_timeout(TIMEOUT).unwrap() {
            CloneEventDto::Phase { .. } => break,
            CloneEventDto::Output { .. } => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    let destination = fixture.parent.join("repo");
    assert!(destination.join("partial.txt").exists());

    cancel_clone(&state, started.operation_id).unwrap();
    let (_, result) = finish(&receiver);
    let CloneFinalDto::Cancelled { inputs } = &result else {
        panic!("not cancelled: {result:?}");
    };
    assert_eq!(inputs.disk, DestinationAfterDto::Nothing);
    assert_eq!(inputs.destination.display, path_string(&destination));
    assert!(
        !destination.exists(),
        "{} was left behind",
        destination.display()
    );
    // What the app answers about that folder never calls it a repository.
    let checked = check_location(&state, path_string(&destination), None).unwrap();
    assert_eq!(checked.state, LocationCheckStateDto::MissingFolder);
    assert!(checked.root.is_none() && checked.repository_id.is_none());
    assert_code(
        open_repository(&state, path_string(&destination)),
        "invalid_path",
    );
}

/// Open resolves a subfolder to its root and a worktree folder to that worktree, and
/// closing a tab deletes nothing (`S2`, `S4`, `S6`, `D3`).
#[test]
fn open_resolves_subfolder_and_worktree_and_close_deletes_nothing() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let subfolder = main.join("sub folder");
    fs::create_dir(&subfolder).unwrap();
    fs::write(subfolder.join("note.txt"), "note\n").unwrap();
    let worktree = temp.0.join("topic repo");
    git(
        &main,
        &["worktree", "add", "-q", "-b", "topic", "../topic repo"],
    );
    // A dirty file and an untracked one: closing must leave them exactly as they are.
    fs::write(main.join("untracked.txt"), "untracked\n").unwrap();
    fs::write(worktree.join("tracked.txt"), "topic change\n").unwrap();
    let before_main = manifest(&main);
    let before_worktree = manifest(&worktree);
    let before_worktrees = git_output(&main, &["worktree", "list", "--porcelain"]);
    assert!(before_worktrees.status.success());

    // A subfolder is its repository's root, and the check says so before anything opens.
    let state = AppState::default();
    let checked = check_location(&state, path_string(&subfolder), None).unwrap();
    assert_eq!(checked.state, LocationCheckStateDto::Subfolder);
    assert_eq!(
        checked.root.as_ref().map(|root| root.display.as_str()),
        Some(path_string(&main).as_str())
    );
    let opened = open_repository(&state, path_string(&subfolder)).unwrap();
    assert_eq!(opened.outcome, OpenOutcomeDto::Opened);
    assert_eq!(opened.repository.root.display, path_string(&main));
    assert!(!opened.repository.is_linked_worktree);
    let again = open_repository(&state, path_string(&subfolder)).unwrap();
    assert_eq!(again.outcome, OpenOutcomeDto::AlreadyOpen);
    assert_eq!(again.repository.id, opened.repository.id);
    assert_eq!(
        check_location(&state, path_string(&main), None)
            .unwrap()
            .state,
        LocationCheckStateDto::AlreadyOpen
    );

    // A linked worktree's own folder opens as that worktree, with it selected, and it
    // is still the one repository: the main folder answers the same tab (`D2`).
    let worktree_state = AppState::default();
    let linked = open_repository(&worktree_state, path_string(&worktree)).unwrap();
    assert_eq!(linked.outcome, OpenOutcomeDto::Opened);
    assert!(linked.repository.is_linked_worktree);
    assert_eq!(linked.repository.root.display, path_string(&worktree));
    let entries = list_worktrees(&worktree_state, linked.repository.id.clone()).unwrap();
    let selected: Vec<String> = entries
        .iter()
        .filter(|entry| entry.is_selected_root)
        .map(|entry| entry.path.display.clone())
        .collect();
    assert_eq!(selected, vec![path_string(&worktree)]);
    let via_main = open_repository(&worktree_state, path_string(&main)).unwrap();
    assert_eq!(via_main.outcome, OpenOutcomeDto::AlreadyOpen);
    assert_eq!(via_main.repository.id, linked.repository.id);

    // Closing the tabs deletes nothing: the same files, byte for byte, and the same
    // worktrees as before (`D3`, `S6`).
    close_repository(&state, opened.repository.id).unwrap();
    close_repository(&worktree_state, linked.repository.id).unwrap();
    assert_eq!(manifest(&main), before_main);
    assert_eq!(manifest(&worktree), before_worktree);
    let after_worktrees = git_output(&main, &["worktree", "list", "--porcelain"]);
    assert!(after_worktrees.status.success());
    assert_eq!(after_worktrees.stdout, before_worktrees.stdout);
}

/// A first-time host key is reported, never trusted, and a first acceptance writes
/// that one line to the disposable HOME's `known_hosts` only (`D11`, `T5`, `T7`).
#[test]
fn unknown_host_key_is_reported_and_accept_writes_one_line_for_it() {
    if !ssh_keygen_available() {
        eprintln!("skipped the host-key probe: ssh-keygen is not installed");
        return;
    }
    let fixture = Fixture::new();
    let host_key = keypair(&fixture.temp.0.join("keys"), "host");
    let known_hosts =
        fixture.ssh_environment(SSH_HOST, &[], &[presented_line(SSH_HOST, &host_key)]);
    let (program, marker) = marker_git(&fixture);
    let state = fixture.state(&program);

    let (_, receiver) = fixture
        .start(&state, fixture.plan(&ssh_url(), "repo"))
        .unwrap();
    let (events, result) = finish(&receiver);
    let CloneFinalDto::HostKeyRequired { report } = &result else {
        panic!("not a host-key answer: {result:?}");
    };
    assert_eq!(report.state, HostKeyStateDto::Unknown);
    assert_eq!((report.host.as_str(), report.port), (SSH_HOST, SSH_PORT));
    // The fingerprint is the one `ssh-keygen -E sha256 -lf` computes for that key.
    assert_eq!(
        report.keys,
        [SshKeyDto {
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: fingerprint(&host_key),
        }]
    );
    assert_eq!(
        report
            .known_hosts
            .as_ref()
            .map(|path| path.display.as_str()),
        Some(path_string(&known_hosts).as_str())
    );
    // Nothing ran and nothing was written before the acceptance.
    assert!(events.is_empty());
    assert!(!marker.exists(), "Git ran for an unknown host key");
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), "");
    assert!(!fixture.parent.join("repo").exists());

    // Accepting the key the screen showed writes it, once, for that host and port.
    let written = accept_host_key(
        &state,
        report.environment.clone(),
        report.host.clone(),
        report.port,
        report.keys[0].key_type.clone(),
        report.keys[0].fingerprint_sha256.clone(),
    )
    .unwrap();
    let AcceptHostKeyDto::Written { path } = &written else {
        panic!("not written: {written:?}");
    };
    assert_eq!(path.display, path_string(&known_hosts));
    let line = fs::read_to_string(&known_hosts).unwrap();
    assert_eq!(line.lines().count(), 1, "{line:?}");
    assert!(
        line.starts_with(&format!("[{SSH_HOST}]:{SSH_PORT} ssh-ed25519 ")),
        "{line:?}"
    );
    // The environment's own tool finds it for that port only.
    assert!(ssh_keygen_finds(
        &format!("[{SSH_HOST}]:{SSH_PORT}"),
        &known_hosts
    ));
    assert!(!ssh_keygen_finds(
        &format!("[{SSH_HOST}]:{}", SSH_PORT + 1),
        &known_hosts
    ));
    assert!(
        !ssh_keygen_finds(SSH_HOST, &known_hosts),
        "found on port 22"
    );
    // A second acceptance of the same key writes nothing.
    let again = accept_host_key(
        &state,
        report.environment.clone(),
        report.host.clone(),
        report.port,
        report.keys[0].key_type.clone(),
        report.keys[0].fingerprint_sha256.clone(),
    )
    .unwrap();
    assert_eq!(again, AcceptHostKeyDto::AlreadyKnown);
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), line);
    // The user's real `~/.ssh` is never touched: every write went to this HOME.
    let real = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| fs::read_to_string(home.join(".ssh/known_hosts")).unwrap_or_default());
    assert!(
        !real.unwrap_or_default().contains(&line),
        "the acceptance wrote the real HOME"
    );
}

/// A trust store that cannot be written refuses the acceptance in its own words,
/// leaves the file byte-identical and still usable (`D11`, the Risks section).
#[test]
fn a_failed_known_hosts_write_leaves_the_file_usable() {
    if !ssh_keygen_available() {
        eprintln!("skipped the host-key probe: ssh-keygen is not installed");
        return;
    }
    let fixture = Fixture::new();
    let keys = fixture.temp.0.join("keys");
    let known = keypair(&keys, "known");
    let presented = keypair(&keys, "presented");
    // The file holds another host's key: it is not empty, and this host is unknown.
    let known_hosts = fixture.ssh_environment(
        SSH_HOST,
        &[presented_line("other.example.invalid", &known)],
        &[presented_line(SSH_HOST, &presented)],
    );
    let (program, _marker) = marker_git(&fixture);
    let state = fixture.state(&program);
    let (_, receiver) = fixture
        .start(&state, fixture.plan(&ssh_url(), "repo"))
        .unwrap();
    let (_, result) = finish(&receiver);
    let CloneFinalDto::HostKeyRequired { report } = &result else {
        panic!("not a host-key answer: {result:?}");
    };
    assert_eq!(report.state, HostKeyStateDto::Unknown);
    let before = fs::read_to_string(&known_hosts).unwrap();
    assert!(ssh_keygen_finds("other.example.invalid", &known_hosts));

    fs::set_permissions(&known_hosts, fs::Permissions::from_mode(0o444)).unwrap();
    // A user that ignores file modes (root) cannot be refused by the kernel.
    if fs::OpenOptions::new()
        .append(true)
        .open(&known_hosts)
        .is_ok()
    {
        eprintln!("skipped the write-failure probe: this user ignores file modes");
        return;
    }
    let refused = accept_host_key(
        &state,
        report.environment.clone(),
        report.host.clone(),
        report.port,
        report.keys[0].key_type.clone(),
        report.keys[0].fingerprint_sha256.clone(),
    )
    .unwrap();
    let AcceptHostKeyDto::Refused { code, .. } = &refused else {
        panic!("not refused: {refused:?}");
    };
    assert_eq!(code, "clone_host_key_write_failed");
    // The write changed nothing, and what was there is still a usable trust store.
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), before);
    assert!(ssh_keygen_finds("other.example.invalid", &known_hosts));
    assert!(!ssh_keygen_finds(
        &format!("[{SSH_HOST}]:{SSH_PORT}"),
        &known_hosts
    ));
}

/// A host whose key changed is reported and never accepted or written (`D11`, the
/// Risks section): the stored entry is the one the environment keeps.
#[test]
fn a_changed_host_key_is_reported_and_never_written() {
    if !ssh_keygen_available() {
        eprintln!("skipped the host-key probe: ssh-keygen is not installed");
        return;
    }
    let fixture = Fixture::new();
    let keys = fixture.temp.0.join("keys");
    let known = keypair(&keys, "known");
    let changed = keypair(&keys, "changed");
    let known_hosts = fixture.ssh_environment(
        SSH_HOST,
        &[known_hosts_line(SSH_HOST, SSH_PORT, &known)],
        &[presented_line(SSH_HOST, &changed)],
    );
    let (program, marker) = marker_git(&fixture);
    let state = fixture.state(&program);
    let (_, receiver) = fixture
        .start(&state, fixture.plan(&ssh_url(), "repo"))
        .unwrap();
    let (_, result) = finish(&receiver);
    let CloneFinalDto::HostKeyChanged { report } = &result else {
        panic!("not a changed key: {result:?}");
    };
    assert_eq!(report.state, HostKeyStateDto::Changed);
    assert_eq!(report.keys[0].fingerprint_sha256, fingerprint(&changed));
    assert!(!marker.exists(), "Git ran for a changed host key");
    let before = fs::read_to_string(&known_hosts).unwrap();
    assert_eq!(before.lines().count(), 1, "{before:?}");

    // Even the key the screen showed is refused, and the file keeps its entry.
    let refused = accept_host_key(
        &state,
        report.environment.clone(),
        report.host.clone(),
        report.port,
        report.keys[0].key_type.clone(),
        report.keys[0].fingerprint_sha256.clone(),
    )
    .unwrap();
    let AcceptHostKeyDto::Refused { code, .. } = &refused else {
        panic!("not refused: {refused:?}");
    };
    assert_eq!(code, "clone_host_key_changed");
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), before);
}

//! Clone and host-key handlers against real Git, real `ssh-keygen` and stand-in
//! tools, in disposable directories and a disposable HOME (`T7`). Git runs
//! through a wrapper that ignores the user's and system configuration, so nothing
//! here depends on this machine's Git setup. This is NOT Windows or WSL proof.
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

use evolgit_core::{Host, RepositoryService};
use evolgit_git::{ClonePlan, CloneRunner, GitRunner, SshHostKeys, SshTools};

use crate::recent::RecentStore;

use super::{
    clone::{accept_host_key, cancel_clone, clone, destination_identity},
    dto::{
        AcceptHostKeyDto, CloneEventDto, CloneFinalDto, ClonePhaseDto, ClonePlanDto,
        CloneStartedDto, DestinationAfterDto, EnvironmentDto, OpenOutcomeDto, SshKeyDto,
    },
    handlers::{close_repository, open_repository, AppState},
    tests::{
        assert_code, git, path_for_windows_host, path_string, scripts::write_executable, TempDir,
    },
};

const TIMEOUT: Duration = Duration::from_secs(30);

/// Where a clone's destination is, and where its source reads from.
pub(super) struct Fixture {
    pub(super) temp: TempDir,
    pub(super) home: PathBuf,
    pub(super) parent: PathBuf,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let temp = TempDir::new();
        let home = temp.0.join("home");
        fs::create_dir_all(home.join(".ssh")).unwrap();
        let parent = temp.0.join("dest");
        fs::create_dir(&parent).unwrap();
        Self { temp, home, parent }
    }

    /// A repository to clone from, with one commit.
    pub(super) fn source(&self, name: &str) -> PathBuf {
        git(&self.temp.0, &["init", "--template=", "-b", "main", name]);
        let repo = self.temp.0.join(name);
        fs::write(repo.join("tracked.txt"), "base\n").unwrap();
        git(&repo, &["add", "tracked.txt"]);
        git(&repo, &["commit", "-m", "base"]);
        repo
    }

    pub(super) fn user_known_hosts(&self) -> PathBuf {
        self.home.join(".ssh").join("known_hosts")
    }

    /// The state a clone runs in: `git` is the program the clone runner starts, and
    /// the host-key tools are the environment's own, pointed at this HOME.
    pub(super) fn state(&self, git: &Path) -> Arc<AppState> {
        let host_keys = self.host_keys();
        Arc::new(
            self.with_recent(
                AppState::default().with_clone_runner(
                    CloneRunner::new()
                        .with_program(git.to_path_buf())
                        .with_host_keys(host_keys),
                ),
            ),
        )
    }

    /// The Recent list of the app data directory of this fixture, never the real one.
    pub(super) fn with_recent(&self, state: AppState) -> AppState {
        state.with_recent(RecentStore::in_directory(self.temp.0.join("app data")))
    }

    /// The state a clone runs in, with a `kill` helper that is not there: Stop cannot
    /// signal Git's tree, so whatever Git started is still running when it is over.
    pub(super) fn state_without_kill_helper(&self, git: &Path) -> Arc<AppState> {
        let host_keys = self.host_keys();
        Arc::new(
            self.with_recent(
                AppState::default().with_clone_runner(
                    CloneRunner::new()
                        .with_program(git.to_path_buf())
                        .with_kill_program(self.temp.0.join("no-kill"))
                        .with_host_keys(host_keys),
                ),
            ),
        )
    }

    /// A state whose clone runs the real Git, isolated from this machine's config.
    pub(super) fn real_git_state(&self) -> Arc<AppState> {
        let wrapper = self.temp.0.join("git-isolated.sh");
        write_executable(
            &wrapper,
            "export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1\nexec git \"$@\"",
        );
        let host_keys = self.host_keys();
        Arc::new(
            self.with_recent(
                AppState::with_service(RepositoryService::with_runner(
                    GitRunner::new().with_program(wrapper.clone()),
                ))
                .with_clone_runner(
                    CloneRunner::new()
                        .with_program(wrapper)
                        .with_host_keys(host_keys),
                ),
            ),
        )
    }

    pub(super) fn plan(&self, url: &str, folder: &str) -> ClonePlanDto {
        ClonePlanDto {
            parent: path_string(&self.parent),
            folder: folder.into(),
            url: url.into(),
        }
    }

    /// The host-key inspector of this HOME: stand-in `ssh` and `ssh-keyscan`, the
    /// real `ssh-keygen` for fingerprints and `known_hosts` lookups.
    pub(super) fn host_keys(&self) -> SshHostKeys {
        SshHostKeys::new()
            .with_home(&self.home)
            .with_timeout(Duration::from_secs(10))
            .with_tools(SshTools {
                keyscan: self.temp.0.join("ssh-keyscan"),
                keygen: PathBuf::from("ssh-keygen"),
                ssh: self.temp.0.join("ssh"),
            })
    }

    /// A home whose `known_hosts` holds `known`, whose `ssh -G` resolves that file,
    /// and whose server presents `presented`. Both are `type base64` public keys.
    pub(super) fn ssh_environment(
        &self,
        host: &str,
        known: &[String],
        presented: &[String],
    ) -> PathBuf {
        let known_hosts = self.user_known_hosts();
        fs::write(&known_hosts, known.concat()).unwrap();
        let globals = self.temp.0.join("system_known_hosts");
        fs::write(&globals, "").unwrap();
        let config = self.temp.0.join("ssh-g.txt");
        fs::write(
            &config,
            format!(
                "hostname {host}\n\
                 fingerprinthash SHA256\n\
                 hashknownhosts no\n\
                 globalknownhostsfile {}\n\
                 userknownhostsfile {}\n",
                globals.display(),
                known_hosts.display()
            ),
        )
        .unwrap();
        // `ssh -G -p <port> <host>`: the disposable configuration, with the port it was given.
        write_executable(
            &self.temp.0.join("ssh"),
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
        let keyscan = self.temp.0.join("ssh-keyscan-output.txt");
        fs::write(&keyscan, presented.concat()).unwrap();
        write_executable(
            &self.temp.0.join("ssh-keyscan"),
            &format!("cat '{}'", keyscan.display()),
        );
        known_hosts
    }

    pub(super) fn start(
        &self,
        state: &Arc<AppState>,
        plan: ClonePlanDto,
    ) -> Result<(CloneStartedDto, mpsc::Receiver<CloneEventDto>), super::error::IpcError> {
        let (sender, receiver) = mpsc::channel();
        let started = clone(state, plan, move |event| {
            let _ = sender.send(event);
        })?;
        Ok((started, receiver))
    }
}

/// Everything up to and including `Finished`; it must be the last event.
pub(super) fn finish(
    receiver: &mpsc::Receiver<CloneEventDto>,
) -> (Vec<CloneEventDto>, CloneFinalDto) {
    let mut events = Vec::new();
    loop {
        match receiver.recv_timeout(TIMEOUT).unwrap() {
            CloneEventDto::Finished { result } => {
                assert!(
                    receiver.recv_timeout(Duration::from_millis(100)).is_err(),
                    "events after Finished"
                );
                return (events, *result);
            }
            event => events.push(event),
        }
    }
}

fn output_of(events: &[CloneEventDto]) -> String {
    events
        .iter()
        .map(|event| match event {
            CloneEventDto::Output { text, .. } => text.as_str(),
            _ => "",
        })
        .collect()
}

fn error_code(result: &CloneFinalDto) -> &str {
    match result {
        CloneFinalDto::Error { code, .. } => code,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// A SHA-256 fingerprint of a `type base64` line, as the real `ssh-keygen` prints it.
pub(super) fn fingerprint(public_key: &str) -> String {
    let mut child = Command::new("ssh-keygen")
        .args(["-E", "sha256", "-lf", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("run ssh-keygen: {error}"));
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

/// A disposable ed25519 key pair; the `type base64` public line.
pub(super) fn keypair(directory: &Path, name: &str) -> String {
    fs::create_dir_all(directory).unwrap();
    let output = Command::new("ssh-keygen")
        .args(["-t", "ed25519", "-N", "", "-C", name, "-f"])
        .arg(directory.join(name))
        .output()
        .unwrap_or_else(|error| panic!("run ssh-keygen: {error}"));
    assert!(output.status.success(), "ssh-keygen: {output:?}");
    fs::read_to_string(directory.join(format!("{name}.pub")))
        .unwrap()
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn presented_line(host: &str, public_key: &str) -> String {
    format!("{host} {public_key}\n")
}

/// A `known_hosts` line for the host and port of the SSH plan.
pub(super) fn known_hosts_line(host: &str, port: u16, public_key: &str) -> String {
    format!("[{host}]:{port} {public_key}\n")
}

pub(super) const SSH_HOST: &str = "git.example.invalid";
pub(super) const SSH_PORT: u16 = 2222;

pub(super) fn ssh_url() -> String {
    format!("ssh://git@{SSH_HOST}:{SSH_PORT}/owner/repo.git")
}

/// A Git that records that it ran and stops there: the host-key cases must never
/// reach it.
pub(super) fn marker_git(fixture: &Fixture) -> (PathBuf, PathBuf) {
    let marker = fixture.temp.0.join("git-ran");
    let program = fixture.temp.0.join("git-marker");
    write_executable(
        &program,
        &format!(
            "for arg in \"$@\"; do [ \"$arg\" = config ] && exit 1; done\ntouch '{}'",
            marker.display()
        ),
    );
    (program, marker)
}

/// A Git that writes what a half-received clone leaves behind, prints one progress
/// line and then waits for Cancel.
pub(super) fn slow_git(fixture: &Fixture, pid_file: &Path) -> PathBuf {
    let program = fixture.temp.0.join("git-slow");
    write_executable(
        &program,
        &format!(
            // Git is also asked for its version, which is not a clone: nothing is
            // created for that call.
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
fn a_local_clone_opens_the_repository_once_and_records_it_in_recent() {
    let fixture = Fixture::new();
    let source = fixture.source("upstream repo");
    let state = fixture.real_git_state();
    let (started, receiver) = fixture
        .start(
            &state,
            fixture.plan(&format!("file://{}", source.display()), "repo"),
        )
        .unwrap();
    assert!(!started.operation_id.is_empty());
    let (events, result) = finish(&receiver);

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
    assert_eq!(repository.environment, EnvironmentDto::Native);
    // The clone's own output was streamed as it ran, in order.
    let text = output_of(&events);
    assert!(text.contains("Cloning into"), "{text}");
    let seqs: Vec<u64> = events
        .iter()
        .filter_map(|event| match event {
            CloneEventDto::Output { seq, .. } => Some(*seq),
            _ => None,
        })
        .collect();
    assert!(seqs.iter().copied().eq(0..seqs.len() as u64), "{seqs:?}");
    // Git wrote the clone and the app opened it: it is one tab, not a second handle.
    let again = open_repository(&state, path_string(&clone)).unwrap();
    assert_eq!(again.outcome, OpenOutcomeDto::AlreadyOpen);
    assert_eq!(again.repository.id, repository.id);
    // The Recent list holds it exactly once.
    let recent = super::handlers::recent_repositories(&state);
    assert_eq!(recent.len(), 1, "{recent:?}");
    assert_eq!(recent[0].path.display, path_string(&clone));
    close_repository(&state, repository.id.clone()).unwrap();

    // A plain local path is a clone source too, and it opens its own tab.
    let (_, receiver) = fixture
        .start(&state, fixture.plan(&path_string(&source), "from path"))
        .unwrap();
    let (_, result) = finish(&receiver);
    let CloneFinalDto::Cloned { repository, .. } = &result else {
        panic!("not cloned from a plain path: {result:?}");
    };
    assert_eq!(
        repository.root.display,
        path_string(&fixture.parent.join("from path"))
    );
    assert_eq!(super::handlers::recent_repositories(&state).len(), 2);
}

#[test]
fn a_gated_git_streams_phases_and_stop_leaves_nothing_behind() {
    let fixture = Fixture::new();
    let pid_file = fixture.temp.0.join("git.pid");
    let state = fixture.state(&slow_git(&fixture, &pid_file));
    let (started, receiver) = fixture
        .start(
            &state,
            fixture.plan("https://git.example.invalid/owner/repo.git", "repo"),
        )
        .unwrap();

    // Both phases Git printed arrived while it was still running, and the partial
    // files are on disk while it runs.
    let mut phases = Vec::new();
    while phases.len() < 2 {
        match receiver.recv_timeout(TIMEOUT).unwrap() {
            CloneEventDto::Phase { phase, percent, .. } => phases.push((phase, percent)),
            other => assert!(matches!(other, CloneEventDto::Output { .. }), "{other:?}"),
        }
    }
    assert_eq!(
        phases,
        [(ClonePhaseDto::Counting, 5), (ClonePhaseDto::Receiving, 10)]
    );
    let destination = fixture.parent.join("repo");
    assert!(destination.join("partial.txt").exists());

    let began = Instant::now();
    cancel_clone(&state, started.operation_id.clone()).unwrap();
    let (_, result) = finish(&receiver);
    assert!(began.elapsed() < TIMEOUT);
    let CloneFinalDto::Cancelled { inputs } = &result else {
        panic!("not cancelled: {result:?}");
    };
    // What Stop left at the destination is reported, and it is nothing.
    assert_eq!(inputs.disk, DestinationAfterDto::Nothing);
    assert!(!destination.exists(), "{} was left", destination.display());
    let pid = fs::read_to_string(&pid_file).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let pid: u32 = pid.trim().parse().unwrap();
    while !is_gone(pid) {
        assert!(Instant::now() < deadline, "stand-in Git is still running");
        std::thread::sleep(Duration::from_millis(20));
    }
    // The operation is over: cancelling again names nothing.
    assert_code(
        cancel_clone(&state, started.operation_id),
        "unknown_operation",
    );
}

#[test]
fn a_stop_that_leaves_gits_work_running_is_reported_as_incomplete() {
    let fixture = Fixture::new();
    let pid_file = fixture.temp.0.join("git.pid");
    let state = fixture.state_without_kill_helper(&slow_git(&fixture, &pid_file));
    let (started, receiver) = fixture
        .start(
            &state,
            fixture.plan("https://git.example.invalid/owner/repo.git", "repo"),
        )
        .unwrap();
    // Running, with part of the clone already on disk.
    receiver.recv_timeout(TIMEOUT).unwrap();
    assert!(fixture.parent.join("repo").join("partial.txt").exists());

    cancel_clone(&state, started.operation_id.clone()).unwrap();
    let (_, result) = finish(&receiver);
    // Stop could not signal Git's tree, so the app says so instead of calling the
    // clone cancelled, and still reports what it left at the destination.
    let CloneFinalDto::CancelIncomplete { inputs } = &result else {
        panic!("not an incomplete stop: {result:?}");
    };
    assert_eq!(inputs.disk, DestinationAfterDto::Nothing);
    assert!(!fixture.parent.join("repo").exists());
    // The destination is free again: the operation ended with its final event.
    assert_code(
        cancel_clone(&state, started.operation_id),
        "unknown_operation",
    );
}

#[test]
fn a_second_clone_into_the_same_destination_is_busy() {
    let fixture = Fixture::new();
    let pid_file = fixture.temp.0.join("git.pid");
    let state = fixture.state(&slow_git(&fixture, &pid_file));
    let (first, receiver) = fixture
        .start(
            &state,
            fixture.plan("https://git.example.invalid/owner/repo.git", "repo"),
        )
        .unwrap();
    // Running once its first progress line arrived.
    receiver.recv_timeout(TIMEOUT).unwrap();
    assert_code(
        fixture.start(
            &state,
            fixture.plan("https://git.example.invalid/owner/repo.git", "repo"),
        ),
        "clone_busy",
    );
    // The same folder named through its parent again is the same destination.
    assert_code(
        fixture.start(
            &state,
            ClonePlanDto {
                parent: path_string(&fixture.parent.join(".")),
                ..fixture.plan("https://git.example.invalid/other/repo.git", "repo")
            },
        ),
        "clone_busy",
    );
    // The first destination is still busy, and a different one is not blocked by it.
    assert_code(
        fixture.start(
            &state,
            fixture.plan("https://git.example.invalid/owner/repo.git", "repo"),
        ),
        "clone_busy",
    );
    let (other, other_receiver) = fixture
        .start(
            &state,
            fixture.plan("https://git.example.invalid/other/repo.git", "other"),
        )
        .unwrap();
    cancel_clone(&state, other.operation_id).unwrap();
    assert!(matches!(
        finish(&other_receiver).1,
        CloneFinalDto::Cancelled { .. }
    ));
    cancel_clone(&state, first.operation_id).unwrap();
    assert!(matches!(
        finish(&receiver).1,
        CloneFinalDto::Cancelled { .. }
    ));
    // Once the final event is out, the destination is free again.
    let (again, again_receiver) = fixture
        .start(
            &state,
            fixture.plan("https://git.example.invalid/owner/repo.git", "repo"),
        )
        .unwrap();
    cancel_clone(&state, again.operation_id).unwrap();
    assert!(matches!(
        finish(&again_receiver).1,
        CloneFinalDto::Cancelled { .. }
    ));
}

/// A destination whose parent folder does not exist yet is still one destination: the
/// path is normalised, so every spelling of the missing folder meets the running clone
/// (`T7`, `T8`).
#[test]
fn a_missing_parent_is_one_busy_guard_identity_however_it_is_spelled() {
    let fixture = Fixture::new();
    let pid_file = fixture.temp.0.join("git.pid");
    let state = fixture.state(&slow_git(&fixture, &pid_file));
    let missing = path_string(&fixture.parent.join("missing"));
    let parent = path_string(&fixture.parent);
    let plan = |p: &str| ClonePlanDto {
        parent: p.into(),
        ..fixture.plan("https://git.example.invalid/owner/repo.git", "repo")
    };
    let (first, receiver) = fixture.start(&state, plan(&missing)).unwrap();
    receiver.recv_timeout(TIMEOUT).unwrap();
    for spelling in [
        format!("{missing}/."),
        format!("{missing}/x/.."),
        format!("{missing}//"),
        format!("{parent}//missing"),
    ] {
        let refused = fixture.start(&state, plan(&spelling)).unwrap_err();
        assert_eq!(refused.code, "clone_busy", "{spelling:?}");
    }
    cancel_clone(&state, first.operation_id).unwrap();
    while let Ok(event) = receiver.recv_timeout(TIMEOUT) {
        if matches!(event, CloneEventDto::Finished { .. }) {
            break;
        }
    }
}

/// Two clones into one real folder are one clone, whichever way its name is cased:
/// each host's filesystem decides. A Windows host's own paths are compared as NTFS
/// compares them, a distribution's and a Linux host's exactly (`T7`).
#[test]
fn one_destination_is_compared_the_way_its_own_filesystem_compares_names() {
    let fixture = Fixture::new();
    let identity = |host: Host, parent: &Path, folder: &str| {
        let plan = ClonePlan::new(
            "https://git.example.invalid/owner/repo.git",
            parent.to_path_buf(),
            folder,
        )
        .unwrap();
        destination_identity(host, &plan)
    };
    // `.../repo` and `.../Repo` are two names of one Windows folder.
    assert_eq!(
        identity(Host::Windows, &fixture.parent, "repo"),
        identity(Host::Windows, &fixture.parent, "Repo")
    );
    // A different folder is still a different destination.
    assert_ne!(
        identity(Host::Windows, &fixture.parent, "repo"),
        identity(Host::Windows, &fixture.parent, "other")
    );
    // A Linux host's filesystem is case-sensitive: those are two folders.
    assert_ne!(
        identity(Host::Linux, &fixture.parent, "repo"),
        identity(Host::Linux, &fixture.parent, "Repo")
    );
    // So is the one inside a distribution, even when the app runs on Windows.
    let distribution = PathBuf::from("\\\\wsl.localhost\\Debian\\home\\u\\dev");
    assert_ne!(
        identity(Host::Windows, &distribution, "repo"),
        identity(Host::Windows, &distribution, "Repo")
    );
}

/// A destination inside a distribution is one destination however the same folder is
/// spelled: either UNC host form, either case of the distribution's name, `.` and `..`
/// components, a doubled separator after the host and a trailing separator all name
/// it, while its own path keeps its case and another distribution is another
/// destination (`T8`).
#[test]
fn a_distribution_destination_is_one_identity_however_it_is_spelled() {
    let identity = |host: Host, parent: &str, folder: &str| {
        let plan = ClonePlan::new(
            "https://git.example.invalid/owner/repo.git",
            PathBuf::from(parent),
            folder,
        )
        .unwrap();
        destination_identity(host, &plan)
    };
    let canonical = r"\\wsl.localhost\Debian\home\u\dev";
    for host in [Host::Windows, Host::Linux] {
        let one = identity(host, canonical, "repo");
        let mut spellings: Vec<&str> = vec![
            r"\\wsl$\Debian\home\u\dev",
            r"\\wsl.localhost\debian\home\u\dev",
            r"\\wsl$\debian\home\u\dev",
            r"\\wsl.localhost\Debian\home\u\dev\",
            r"\\wsl.localhost\Debian\home\u\dev/",
            r"\\wsl.localhost\Debian\home\u\.\dev",
            r"\\wsl.localhost\Debian\home\other\..\u\dev",
            r"\\wsl.localhost\Debian\home\u\\dev",
            // A doubled separator after the host is the same share and folder.
            r"\\wsl.localhost\\Debian\home\u\dev",
            r"\\wsl$\\debian\home\u\dev",
            r"\\wsl.localhost\Debian\\home\u\dev",
            r"\\wsl.localhost\/Debian\home/u/dev",
        ];
        if host == Host::Windows {
            // `//host/share` is a UNC path only on Windows.
            spellings.push("//wsl.localhost/Debian/home/u/dev");
            spellings.push("//wsl$/debian/home/./u/other/../dev/");
            spellings.push("//wsl.localhost//Debian/home/u/dev");
        }
        for spelling in spellings {
            assert_eq!(
                one,
                identity(host, spelling, "repo"),
                "{host:?}: {spelling}"
            );
        }
        // The distribution's filesystem is case-sensitive, and another folder or
        // another distribution is another destination.
        assert_ne!(one, identity(host, canonical, "Repo"), "{host:?}");
        assert_ne!(
            one,
            identity(host, r"\\wsl.localhost\Debian\home\u\other", "repo"),
            "{host:?}"
        );
        assert_ne!(
            one,
            identity(host, r"\\wsl.localhost\Ubuntu\home\u\dev", "repo"),
            "{host:?}"
        );
    }
}

/// A destination whose parent does not exist yet is still one destination however its
/// name is spelled: `…/missing` and `…/missing/x/..` are one folder, `.` changes
/// nothing, and a Windows host's own case fold still applies (`T7`). Canonicalising is
/// impossible there, so the app normalises the path lexically.
#[test]
fn a_missing_native_parent_is_one_identity_however_it_is_spelled() {
    let fixture = Fixture::new();
    let parent = fixture.parent.join("missing");
    let identity = |host: Host, parent: &Path, folder: &str| {
        let plan = ClonePlan::new(
            "https://git.example.invalid/owner/repo.git",
            parent.to_path_buf(),
            folder,
        )
        .unwrap();
        destination_identity(host, &plan)
    };
    for host in [Host::Windows, Host::Linux] {
        let one = identity(host, &parent, "repo");
        for spelling in [
            parent.join("x").join(".."),
            parent.join("."),
            parent.join("x").join(".").join(".."),
            PathBuf::from(parent.display().to_string() + "/"),
        ] {
            assert_eq!(
                one,
                identity(host, &spelling, "repo"),
                "{host:?}: {spelling:?}"
            );
        }
        // Another folder below the missing parent is another destination.
        assert_ne!(
            one,
            identity(host, &parent.join("other"), "repo"),
            "{host:?}"
        );
    }
    // The Windows case fold still applies when the parent does not exist…
    assert_eq!(
        identity(Host::Windows, &parent, "repo"),
        identity(Host::Windows, &fixture.parent.join("Missing"), "repo")
    );
    // …and a Linux host's filesystem is case-sensitive.
    assert_ne!(
        identity(Host::Linux, &parent, "repo"),
        identity(Host::Linux, &fixture.parent.join("Missing"), "repo")
    );
    // A `..` never climbs above the path's root, so the root is kept.
    assert_eq!(
        identity(Host::Linux, Path::new("/missing/x/../.."), "repo"),
        identity(Host::Linux, Path::new("/"), "repo")
    );
    assert_eq!(
        identity(Host::Windows, Path::new(r"C:\missing\x\..\.."), "repo"),
        identity(Host::Windows, Path::new(r"C:\"), "repo")
    );
}

/// A Windows spelling of a missing parent is one destination only on a Windows host:
/// there `\` is a separator and a drive is a root, so `C:\dev` and `C:/dev` are one
/// folder however its name is cased. On a Linux host they are two folders, and a clone
/// into one must not answer `clone_busy` for the other (`T7`, `T8`).
#[test]
fn a_windows_spelling_of_a_missing_parent_is_folded_only_on_windows() {
    let identity = |host: Host, parent: &str| {
        let plan = ClonePlan::new(
            "https://git.example.invalid/owner/repo.git",
            PathBuf::from(parent),
            "repo",
        )
        .unwrap();
        destination_identity(host, &plan)
    };
    // Windows: both separators, the drive's case and the name's case name one
    // destination.
    assert_eq!(
        identity(Host::Windows, r"C:\evolgit-probe\missing"),
        identity(Host::Windows, "C:/evolgit-probe/missing")
    );
    assert_eq!(
        identity(Host::Windows, r"c:\evolgit-probe\missing"),
        identity(Host::Windows, "C:/evolgit-probe/missing")
    );
    // Linux: a backslash is part of a name, so those are two folders and neither
    // blocks the other.
    assert_ne!(
        identity(Host::Linux, r"C:\evolgit-probe\missing"),
        identity(Host::Linux, "C:/evolgit-probe/missing")
    );
    assert_ne!(
        identity(Host::Linux, r"c:\evolgit-probe\missing"),
        identity(Host::Linux, "C:/evolgit-probe/missing")
    );
    // The missing-parent normalisation of each host's own rules is unchanged.
    assert_eq!(
        identity(Host::Linux, "/missing/x/.."),
        identity(Host::Linux, "/missing")
    );
    assert_eq!(
        identity(Host::Windows, r"C:\missing\x\.."),
        identity(Host::Windows, r"C:\missing")
    );
}

/// A destination whose parent is missing is still one destination however it is
/// spelled: a `..` in the middle of the typed name names the running clone, so no
/// second Git writes into it (`T7`, `T8`).
#[test]
fn a_missing_parent_spelled_with_a_dot_dot_is_the_running_destination() {
    let fixture = Fixture::new();
    let pid_file = fixture.temp.0.join("git.pid");
    let state = fixture.state(&slow_git(&fixture, &pid_file));
    let missing = fixture.parent.join("missing");
    let plan = |parent: &Path| ClonePlanDto {
        parent: path_string(parent),
        ..fixture.plan("https://git.example.invalid/owner/repo.git", "repo")
    };
    let (first, receiver) = fixture.start(&state, plan(&missing)).unwrap();
    receiver.recv_timeout(TIMEOUT).unwrap();
    assert_code(
        fixture.start(&state, plan(&missing.join("x").join(".."))),
        "clone_busy",
    );
    cancel_clone(&state, first.operation_id).unwrap();
    while let Ok(event) = receiver.recv_timeout(TIMEOUT) {
        if matches!(event, CloneEventDto::Finished { .. }) {
            break;
        }
    }
}

#[test]
fn a_destination_that_is_not_empty_is_refused_and_nothing_is_overwritten() {
    let fixture = Fixture::new();
    // An injected Windows native route and a program that cannot start:
    // the filesystem guard must refuse the plan before any Git output.
    let state = Arc::new(
        fixture.with_recent(
            AppState::default()
                .with_host(Host::Windows)
                .with_clone_runner(
                    CloneRunner::new().with_program(fixture.temp.0.join("git-never")),
                ),
        ),
    );
    let destination = fixture.parent.join("repo");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("keep.txt"), "keep\n").unwrap();

    let (_, receiver) = fixture
        .start(
            &state,
            ClonePlanDto {
                parent: path_for_windows_host(&fixture.parent),
                ..fixture.plan("https://git.example.invalid/owner/repo.git", "repo")
            },
        )
        .unwrap();
    let (events, result) = finish(&receiver);
    assert!(events.is_empty());
    assert_eq!(error_code(&result), "clone_destination_not_empty");
    assert_eq!(fs::read(destination.join("keep.txt")).unwrap(), b"keep\n");
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
}

#[test]
fn a_git_that_refuses_reports_its_kind_and_keeps_every_input() {
    let fixture = Fixture::new();
    let message = fixture.temp.0.join("stderr.txt");
    let program = fixture.temp.0.join("git-refusing");
    write_executable(
        &program,
        &format!("cat '{}' >&2\nexit 128", message.display()),
    );
    let state = fixture.state(&program);
    let destination = fixture.parent.join("repo");

    let auth = "clone_authentication_failed";
    let not_found = "clone_repository_not_found";
    let windows = "fatal: unable to get password from user\n";
    for (host, stderr, expected) in [
        ("gitlab.com", windows, auth),
        (
            "gitlab.com",
            "fatal: could not read Username for 'https://gitlab.com': terminal prompts disabled\n",
            auth,
        ),
        (
            "gitlab.com",
            "fatal: could not read Password for 'https://gitlab.com': terminal prompts disabled\n",
            auth,
        ),
        ("github.com", windows, not_found),
        (
            "github.com",
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled\n",
            not_found,
        ),
        (
            "github.com",
            "fatal: could not read Password for 'https://github.com': terminal prompts disabled\n",
            auth,
        ),
        (
            "git.example.invalid",
            "fatal: repository 'https://git.example.invalid/owner/repo.git/' not found\n",
            not_found,
        ),
        (
            "git.example.invalid",
            "fatal: unable to access 'https://git.example.invalid/': Could not resolve host: git.example.invalid\n",
            "clone_network_unreachable",
        ),
        (
            "git.example.invalid",
            "fatal: destination path 'repo' already exists and is not an empty directory.\n",
            "clone_destination_not_empty",
        ),
        (
            "git.example.invalid",
            "fatal: something else happened\n",
            "clone_failed",
        ),
    ] {
        fs::write(&message, stderr).unwrap();
        let plan = fixture.plan(&format!("https://{host}/owner/repo.git"), "repo");
        let (_, receiver) = fixture.start(&state, plan.clone()).unwrap();
        let (events, result) = finish(&receiver);
        let CloneFinalDto::Failed {
            code,
            exit_code,
            output,
            inputs,
        } = result
        else {
            panic!("not a failure: {result:?}");
        };
        assert_eq!(code, expected, "{host}: {stderr}");
        assert_eq!(exit_code, Some(128));
        assert_eq!(output.stdout, "");
        assert_eq!(output.stderr, stderr);
        assert!(!output.truncated);
        assert_eq!(output_of(&events), stderr);
        assert_eq!(inputs.plan, plan);
        assert_eq!(inputs.destination.display, path_string(&destination));
        assert_eq!(inputs.disk, DestinationAfterDto::Nothing);
        assert!(!destination.exists());
        assert!(super::handlers::recent_repositories(&state).is_empty());
    }
}

#[test]
fn an_unknown_host_key_is_reported_before_git_runs_and_the_acceptance_writes_only_this_home() {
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
    assert_eq!(report.host, SSH_HOST);
    assert_eq!(report.port, SSH_PORT);
    assert_eq!(report.user.as_deref(), Some("git"));
    assert_eq!(report.environment, EnvironmentDto::Native);
    assert_eq!(report.state, super::dto::HostKeyStateDto::Unknown);
    assert_eq!(
        report.keys,
        [SshKeyDto {
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: fingerprint(&host_key),
        }]
    );
    // The screen says which file an acceptance would write.
    assert_eq!(
        report
            .known_hosts
            .as_ref()
            .map(|path| path.display.as_str()),
        Some(path_string(&known_hosts).as_str())
    );
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), "");
    assert!(!marker.exists(), "git clone ran for an unknown host key");
    assert!(events.is_empty());
    assert!(!fixture.parent.join("repo").exists());

    // Accepting the key the screen showed writes it, and only there.
    let written = accept_host_key(
        &state,
        EnvironmentDto::Native,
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
    let written_line = fs::read_to_string(&known_hosts).unwrap();
    assert!(
        written_line.starts_with(&format!("[{SSH_HOST}]:{SSH_PORT} ssh-ed25519 ")),
        "{written_line}"
    );
    assert_eq!(written_line.lines().count(), 1);
    // The second acceptance of the same key writes nothing.
    assert_eq!(
        accept_host_key(
            &state,
            EnvironmentDto::Native,
            report.host.clone(),
            report.port,
            report.keys[0].key_type.clone(),
            report.keys[0].fingerprint_sha256.clone(),
        )
        .unwrap(),
        AcceptHostKeyDto::AlreadyKnown
    );
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), written_line);
}

#[test]
fn host_key_scan_distinguishes_a_refused_connection_from_an_unsupported_kex() {
    for (diagnostic, code, message) in [
        (
            "connect (`localhost'): Connection refused",
            "clone_network_unreachable",
            "No host key was presented: ssh-keyscan: Connection refused",
        ),
        (
            "choose_kex: unsupported KEX method sntrup761x25519-sha512",
            "clone_host_key_check_failed",
            "The installed ssh-keyscan does not support the server's SSH key exchange method. Update OpenSSH in this environment and try again.",
        ),
    ] {
        let fixture = Fixture::new();
        let known_hosts = fixture.ssh_environment("localhost", &[], &[]);
        write_executable(
            &fixture.temp.0.join("ssh-keyscan"),
            &format!("echo '# localhost:2222 SSH-2.0-OpenSSH' >&2\ncat >&2 <<'EOF'\n{diagnostic}\nEOF\nexit 1"),
        );
        let (program, marker) = marker_git(&fixture);
        let state = fixture.state(&program);
        let (_, receiver) = fixture
            .start(&state, fixture.plan("ssh://git@localhost:2222/owner/repo.git", "repo"))
            .unwrap();
        let (events, result) = finish(&receiver);
        assert!(events.is_empty());
        assert_eq!(error_code(&result), code);
        let CloneFinalDto::Error { message: detail, .. } = result else {
            panic!("expected a refusal");
        };
        assert_eq!(detail, message);
        assert_eq!(fs::read_to_string(&known_hosts).unwrap(), "");
        assert!(!marker.exists());
        assert!(!fixture.parent.join("repo").exists());
    }
}

#[test]
fn an_ambiguous_known_hosts_list_is_not_used_for_review() {
    let fixture = Fixture::new();
    let host_key = keypair(&fixture.temp.0.join("keys"), "host");
    let known_hosts =
        fixture.ssh_environment(SSH_HOST, &[], &[presented_line(SSH_HOST, &host_key)]);
    let path = fixture.temp.0.join("ssh-g.txt");
    let original = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        original.replace(
            &format!("userknownhostsfile {}", known_hosts.display()),
            &format!("userknownhostsfile {} relative", known_hosts.display()),
        ),
    )
    .unwrap();
    let (program, marker) = marker_git(&fixture);
    let state = fixture.state(&program);
    let (_, receiver) = fixture
        .start(&state, fixture.plan(&ssh_url(), "repo"))
        .unwrap();
    let (events, result) = finish(&receiver);
    assert!(events.is_empty());
    assert_eq!(error_code(&result), "clone_host_key_check_failed");
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), "");
    assert!(!known_hosts.with_file_name("known_hosts relative").exists());
    assert!(!marker.exists());
    assert!(!fixture.parent.join("repo").exists());
}

#[test]
fn a_review_cannot_write_again_after_the_accepted_key_is_removed() {
    let fixture = Fixture::new();
    let host_key = keypair(&fixture.temp.0.join("keys"), "host");
    let known_hosts =
        fixture.ssh_environment(SSH_HOST, &[], &[presented_line(SSH_HOST, &host_key)]);
    let (program, marker) = marker_git(&fixture);
    let state = fixture.state(&program);
    let (_, receiver) = fixture
        .start(&state, fixture.plan(&ssh_url(), "repo"))
        .unwrap();
    assert!(matches!(
        finish(&receiver).1,
        CloneFinalDto::HostKeyRequired { .. }
    ));
    let accept = || {
        accept_host_key(
            &state,
            EnvironmentDto::Native,
            SSH_HOST.into(),
            SSH_PORT,
            "ssh-ed25519".into(),
            fingerprint(&host_key),
        )
        .unwrap()
    };
    assert!(matches!(accept(), AcceptHostKeyDto::Written { .. }));

    fs::write(&known_hosts, "# trust removed outside EvolGit\n").unwrap();
    let refused = accept();
    assert!(
        matches!(refused, AcceptHostKeyDto::Refused { code, .. } if code == "clone_host_key_review_stale")
    );
    assert_eq!(
        fs::read_to_string(&known_hosts).unwrap(),
        "# trust removed outside EvolGit\n"
    );
    assert!(!marker.exists());
    assert!(!fixture.parent.join("repo").exists());
}

#[test]
fn accepting_uses_the_latest_review_and_a_retry_refreshes_it() {
    let fixture = Fixture::new();
    let host_key = keypair(&fixture.temp.0.join("keys"), "host");
    fixture.ssh_environment(SSH_HOST, &[], &[presented_line(SSH_HOST, &host_key)]);
    write_executable(
        &fixture.temp.0.join("ssh"),
        &format!("printf 'hostname {SSH_HOST}\\nport {SSH_PORT}\\nglobalknownhostsfile none\\nuserknownhostsfile %s/known_hosts\\n' \"$PWD\""),
    );
    let (program, marker) = marker_git(&fixture);
    let state = fixture.state(&program);
    let a = &fixture.parent;
    let b = &fixture.temp.0;
    let line = known_hosts_line(SSH_HOST, SSH_PORT, &host_key);
    for (index, (parent, folder)) in [(a, "a"), (b, "b"), (a, "a")].into_iter().enumerate() {
        let mut plan = fixture.plan(&ssh_url(), folder);
        plan.parent = path_string(parent);
        let (_, receiver) = fixture.start(&state, plan).unwrap();
        let (events, result) = finish(&receiver);
        assert!(events.is_empty());
        assert!(matches!(result, CloneFinalDto::HostKeyRequired { .. }));
        if index == 0 {
            continue;
        }
        assert!(!a.join("known_hosts").exists());
        let accepted = accept_host_key(
            &state,
            EnvironmentDto::Native,
            SSH_HOST.into(),
            SSH_PORT,
            "ssh-ed25519".into(),
            fingerprint(&host_key),
        )
        .unwrap();
        let expected = parent.join("known_hosts");
        assert!(
            matches!(&accepted, AcceptHostKeyDto::Written { path } if path.display == path_string(&expected)),
            "{accepted:?}"
        );
        assert_eq!(fs::read_to_string(expected).unwrap(), line);
    }
    assert!(!marker.exists());
    assert!(!a.join("a").exists());
    assert!(!b.join("b").exists());
}

#[test]
fn an_acceptance_without_a_review_is_refused_without_writing() {
    let fixture = Fixture::new();
    let host_key = keypair(&fixture.temp.0.join("keys"), "host");
    let known_hosts =
        fixture.ssh_environment(SSH_HOST, &[], &[presented_line(SSH_HOST, &host_key)]);
    let (program, marker) = marker_git(&fixture);
    let state = fixture.state(&program);

    let refused = accept_host_key(
        &state,
        EnvironmentDto::Native,
        SSH_HOST.into(),
        SSH_PORT,
        "ssh-ed25519".into(),
        fingerprint(&host_key),
    )
    .unwrap();
    assert_eq!(
        refused,
        AcceptHostKeyDto::Refused {
            code: "clone_host_key_review_stale".into(),
            message: "The host-key review no longer identifies one SSH trust store. Retry the clone to review the key again.".into(),
        }
    );
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), "");
    assert!(!marker.exists());
    assert!(!fixture.parent.join("repo").exists());
}

#[test]
fn an_acceptance_of_a_fingerprint_that_is_not_presented_writes_nothing() {
    let fixture = Fixture::new();
    let host_key = keypair(&fixture.temp.0.join("keys"), "host");
    let known_hosts =
        fixture.ssh_environment(SSH_HOST, &[], &[presented_line(SSH_HOST, &host_key)]);
    let (program, _) = marker_git(&fixture);
    let state = fixture.state(&program);
    let (_, receiver) = fixture
        .start(&state, fixture.plan(&ssh_url(), "repo"))
        .unwrap();
    assert!(matches!(
        finish(&receiver).1,
        CloneFinalDto::HostKeyRequired { .. }
    ));

    let refused = accept_host_key(
        &state,
        EnvironmentDto::Native,
        SSH_HOST.into(),
        SSH_PORT,
        "ssh-ed25519".into(),
        "SHA256:not-the-key-you-saw".into(),
    )
    .unwrap();
    let AcceptHostKeyDto::Refused { code, message } = &refused else {
        panic!("not refused: {refused:?}");
    };
    assert_eq!(code, "clone_host_key_fingerprint_mismatch");
    assert!(message.contains("SHA256:not-the-key-you-saw"), "{message}");
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), "");
}

#[test]
fn an_acceptance_never_writes_a_key_the_environment_knows_differently() {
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
    assert_eq!(report.state, super::dto::HostKeyStateDto::Changed);
    assert_eq!(report.keys[0].fingerprint_sha256, fingerprint(&changed));
    assert!(!marker.exists(), "git clone ran for a changed host key");

    // The presented key is refused, even when the screen shows it, and the
    // known_hosts of the environment keeps the entry it had.
    let before = fs::read_to_string(&known_hosts).unwrap();
    let refused = accept_host_key(
        &state,
        EnvironmentDto::Native,
        report.host.clone(),
        report.port,
        report.keys[0].key_type.clone(),
        report.keys[0].fingerprint_sha256.clone(),
    )
    .unwrap();
    assert_eq!(
        refused,
        AcceptHostKeyDto::Refused {
            code: "clone_host_key_changed".into(),
            message: refused_message(&refused),
        }
    );
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), before);
    assert_eq!(before.lines().count(), 1);
}

/// The message of a typed refusal, for a test that compares the whole answer.
fn refused_message(answer: &AcceptHostKeyDto) -> String {
    match answer {
        AcceptHostKeyDto::Refused { message, .. } => message.clone(),
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn a_host_key_that_cannot_be_checked_is_reported_and_nothing_runs() {
    let fixture = Fixture::new();
    let (program, marker) = marker_git(&fixture);
    let state = fixture.state(&program);
    let (_, receiver) = fixture
        .start(&state, fixture.plan(&ssh_url(), "repo"))
        .unwrap();
    let (_, result) = finish(&receiver);
    assert_eq!(error_code(&result), "clone_host_key_check_failed");
    assert!(!marker.exists());
    assert!(!fixture.parent.join("repo").exists());
}

#[test]
fn a_plan_git_cannot_run_starts_nothing() {
    let fixture = Fixture::new();
    let state = fixture.real_git_state();
    for (plan, expected) in [
        (fixture.plan("", "repo"), "invalid_clone_plan"),
        (
            fixture.plan("https://git.example.invalid/owner/repo.git", "../repo"),
            "invalid_clone_plan",
        ),
        (
            ClonePlanDto {
                parent: "relative/parent".into(),
                ..fixture.plan("https://git.example.invalid/owner/repo.git", "repo")
            },
            "invalid_clone_plan",
        ),
    ] {
        assert_code(fixture.start(&state, plan), expected);
    }
    assert_eq!(fs::read_dir(&fixture.parent).unwrap().count(), 0);
}

/// A plain UNC parent keeps the strict rule of slice 1: a repeated separator before
/// the share's name is not an absolute path, so the clone is refused in the same
/// words as before and Git never runs. Only the WSL hosts tolerate the doubled
/// separator (`T7`, `T8`).
#[test]
fn a_plain_unc_parent_with_a_doubled_separator_is_refused_before_git_runs() {
    let fixture = Fixture::new();
    let (program, marker) = marker_git(&fixture);
    let state = fixture.state(&program);
    for parent in [
        r"\\server\\share\missing",
        r"\\server\\share",
        r"\\server\\\share\missing",
    ] {
        let refused = fixture
            .start(
                &state,
                ClonePlanDto {
                    parent: parent.into(),
                    ..fixture.plan("https://git.example.invalid/owner/repo.git", "repo")
                },
            )
            .unwrap_err();
        assert_eq!(refused.code, "invalid_clone_plan", "{parent:?}");
        assert_eq!(
            refused.message, "The destination parent must be an absolute path",
            "{parent:?}"
        );
    }
    assert!(!marker.exists());
}

/// A `//` parent of a Windows host that names no UNC share is refused in the words
/// of a path that is not absolute, before any Git runs (`T7`).
#[test]
fn a_forward_slash_parent_that_names_no_unc_share_is_refused_before_git_runs() {
    let fixture = Fixture::new();
    let (program, marker) = marker_git(&fixture);
    let state = Arc::new(
        AppState::default()
            .with_host(Host::Windows)
            .with_clone_runner(CloneRunner::new().with_program(program)),
    );
    for parent in ["//server//share/repo", "//home", "//wsl.localhost"] {
        let refused = fixture
            .start(
                &state,
                ClonePlanDto {
                    parent: parent.into(),
                    ..fixture.plan("https://git.example.invalid/owner/repo.git", "repo")
                },
            )
            .unwrap_err();
        assert_eq!(refused.code, "invalid_path", "{parent:?}");
        assert_eq!(
            refused.message, "Invalid path: expected an absolute Unix, drive, or UNC path",
            "{parent:?}"
        );
    }
    assert!(!marker.exists());
}

#[test]
fn a_distribution_destination_of_a_distribution_that_is_not_enabled_is_refused() {
    let fixture = Fixture::new();
    let state = Arc::new(
        AppState::default()
            .with_host(Host::Windows)
            .with_clone_runner(CloneRunner::new().with_program(fixture.temp.0.join("git-never"))),
    );
    let plan = ClonePlanDto {
        parent: "\\\\wsl.localhost\\Debian\\home\\u\\dev".into(),
        folder: "repo".into(),
        url: "https://git.example.invalid/owner/repo.git".into(),
    };
    assert_code(
        fixture.start(&state, plan),
        "clone_in_distribution_unavailable",
    );
    // The acceptance writes in the environment's own `known_hosts`, which only that
    // distribution's enabled agent can reach: it is refused with the same code.
    assert_code(
        accept_host_key(
            &state,
            EnvironmentDto::Wsl {
                distro: "Debian".into(),
            },
            SSH_HOST.into(),
            SSH_PORT,
            "ssh-ed25519".into(),
            "SHA256:presented".into(),
        ),
        "clone_in_distribution_unavailable",
    );
    // A Linux path on a Windows host belongs to no environment either.
    assert_code(
        fixture.start(
            &state,
            ClonePlanDto {
                parent: "/home/u/dev".into(),
                ..fixture.plan("https://git.example.invalid/owner/repo.git", "repo")
            },
        ),
        "linux_path_on_windows",
    );
}

#[test]
fn cancelling_an_unknown_operation_is_a_stable_error() {
    let state = AppState::default();
    assert_code(cancel_clone(&state, "op99".into()), "unknown_operation");
    assert_code(cancel_clone(&state, String::new()), "unknown_operation");
}

#[test]
fn an_acceptance_names_a_remote_the_ssh_module_can_use() {
    // The host and port the screen shows are arguments to the environment's own
    // tools; a host that would be read as an option is refused before anything runs.
    let fixture = Fixture::new();
    let known_hosts = fixture.ssh_environment(SSH_HOST, &[], &[]);
    let state = fixture.state(&fixture.temp.0.join("git-never"));
    // A host the environment's tools would read as an option is refused as an input
    // the clone cannot be run with, in its own words (`T7`).
    let refused = accept_host_key(
        &state,
        EnvironmentDto::Native,
        "-oProxyCommand=touch /tmp/pwned".into(),
        SSH_PORT,
        "ssh-ed25519".into(),
        "SHA256:presented".into(),
    )
    .unwrap_err();
    assert_eq!(refused.code, "invalid_clone_plan");
    assert!(
        refused.message.contains("-oProxyCommand=touch /tmp/pwned"),
        "{}",
        refused.message
    );
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), "");
}

/// The distribution route (`T8`): the "distribution" is the fake `wsl` of this
/// suite, a launcher that runs the real agent on this machine, so the clone runs in
/// the agent exactly as it would inside a distribution. Linux proof only; NOT WSL
/// proof, and the paths are this machine's.
mod distribution {
    use std::{fs, path::Path, sync::Arc, time::Duration};

    use evolgit_agent_client::{AgentClient, Launcher};

    use super::super::{
        handlers::{recent_repositories, WslAgents},
        tests::wsl,
    };
    use super::*;

    impl Fixture {
        /// The state of a test whose `Debian` distribution runs `client`.
        fn distribution_state(&self, client: AgentClient) -> Arc<AppState> {
            let agents = WslAgents::default();
            agents.enable("Debian", client);
            Arc::new(self.with_recent(AppState::default().with_wsl_agents(agents)))
        }

        /// The distribution's spelling of a path of this machine.
        fn unc(&self, path: &Path) -> String {
            wsl::unc("wsl.localhost", "Debian", path)
        }

        fn distribution_plan(&self, url: &str, folder: &str) -> ClonePlanDto {
            ClonePlanDto {
                parent: self.unc(&self.parent),
                folder: folder.into(),
                url: url.into(),
            }
        }

        /// A launcher that runs the real agent with `home` and `path` (when given),
        /// so an acceptance writes a disposable `known_hosts` and never the real one.
        fn agent(&self, name: &str, home: Option<&Path>, path: Option<&Path>) -> AgentClient {
            let script = self.temp.0.join(name);
            let mut body = String::new();
            if let Some(home) = home {
                body.push_str(&format!("export HOME='{}'\n", home.display()));
            }
            if let Some(path) = path {
                body.push_str(&format!("export PATH='{}'\n", path.display()));
            }
            body.push_str(&format!(
                "exec '{}' --stdio\n",
                wsl::agent_binary().display()
            ));
            fs::write(&script, body).unwrap();
            AgentClient::new(Launcher::new("/bin/sh", [script]))
                .with_timeouts(Duration::from_secs(10), Duration::from_secs(10))
        }
    }

    #[test]
    fn a_clone_into_a_distribution_runs_in_its_agent_and_opens_one_tab_there() {
        let fixture = Fixture::new();
        let source = fixture.source("upstream repo");
        let state = fixture.distribution_state(fixture.agent("agent.sh", None, None));
        let plan = fixture.distribution_plan(&format!("file://{}", source.display()), "repo");
        let (_, receiver) = fixture.start(&state, plan).unwrap();
        let (events, result) = finish(&receiver);

        let CloneFinalDto::Cloned {
            repository,
            destination,
        } = &result
        else {
            panic!("not cloned: {result:?}");
        };
        // The agent wrote the clone on this machine's filesystem, inside the
        // destination the user chose (seen here through the distribution's path).
        let clone = fixture.parent.join("repo");
        assert!(clone.join(".git").is_dir());
        assert_eq!(destination.display, fixture.unc(&clone));
        assert_eq!(
            repository.environment,
            EnvironmentDto::Wsl {
                distro: "Debian".into()
            }
        );
        // The app opened it through the agent: the tab is the distribution's, and its
        // root is the path the agent reported, which is the distribution's own.
        assert_eq!(
            repository.root.display,
            path_string(&clone),
            "the tab's root is the agent's spelling"
        );
        let text = output_of(&events);
        assert!(text.contains("Cloning into"), "{text}");
        assert!(
            events
                .iter()
                .any(|event| matches!(event, CloneEventDto::Phase { .. })),
            "no phase was streamed: {events:?}"
        );
        // One tab, recorded once in the Recent list (`D2`). The entry keeps the path
        // the agent reported, as every Open does; T8 does not change that spelling.
        let recent = recent_repositories(&state);
        assert_eq!(recent.len(), 1, "{recent:?}");
        assert_eq!(recent[0].path.display, path_string(&clone));
        assert_eq!(
            recent[0].environment,
            EnvironmentDto::Wsl {
                distro: "Debian".into()
            }
        );
        let again = open_repository(&state, fixture.unc(&clone)).unwrap();
        assert_eq!(again.outcome, OpenOutcomeDto::AlreadyOpen);
        assert_eq!(again.repository.id, repository.id);
    }

    #[test]
    fn a_distribution_destination_that_is_not_empty_is_refused_and_nothing_is_overwritten() {
        let fixture = Fixture::new();
        let source = fixture.source("upstream repo");
        let state = fixture.distribution_state(fixture.agent("agent.sh", None, None));
        let plan = fixture.distribution_plan(&format!("file://{}", source.display()), "repo");
        let destination = fixture.parent.join("repo");
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("keep.txt"), "keep\n").unwrap();
        let (_, receiver) = fixture.start(&state, plan).unwrap();
        let (_, result) = finish(&receiver);
        assert_eq!(error_code(&result), "clone_destination_not_empty");
        assert_eq!(
            fs::read_to_string(destination.join("keep.txt")).unwrap(),
            "keep\n"
        );
        // Nothing was registered and the destination is free again.
        assert!(recent_repositories(&state).is_empty());
    }

    #[test]
    fn cancelling_a_distribution_clone_stops_it_in_its_agent() {
        let fixture = Fixture::new();
        let pid_file = fixture.temp.0.join("git.pid");
        let slow = slow_git(&fixture, &pid_file);
        // The agent runs the stand-in Git first on its `PATH`: the clone never leaves
        // the machine, and Stop has to stop it inside the agent.
        write_executable(
            &fixture.temp.0.join("git"),
            &format!(
                "for arg in \"$@\"; do\n\
                 \x20 case \"$arg\" in --version|version) echo 'git version 2.47.3'; exit 0;; esac\n\
                 done\n\
                 exec '{}' \"$@\"",
                slow.display()
            ),
        );
        let tools = tools_path(&fixture);
        let state =
            fixture.distribution_state(fixture.agent("agent.sh", None, Some(Path::new(&tools))));
        let plan = fixture.distribution_plan("https://git.example.invalid/owner/repo.git", "repo");
        let (started, receiver) = fixture.start(&state, plan).unwrap();
        // Running once the agent streamed Git's first progress line.
        loop {
            match receiver.recv_timeout(TIMEOUT).unwrap() {
                CloneEventDto::Phase { .. } => break,
                CloneEventDto::Output { .. } => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        let destination = fixture.parent.join("repo");
        assert!(destination.join("partial.txt").exists());
        cancel_clone(&state, started.operation_id.clone()).unwrap();
        let (_, result) = finish(&receiver);
        let CloneFinalDto::Cancelled { inputs } = &result else {
            panic!("not cancelled: {result:?}");
        };
        assert_eq!(inputs.disk, DestinationAfterDto::Nothing);
        assert_eq!(inputs.destination.display, fixture.unc(&destination));
        assert!(!destination.exists(), "the destination was left behind");
        assert_code(
            cancel_clone(&state, started.operation_id),
            "unknown_operation",
        );
    }

    /// One clone at a time per destination, and a folder inside a distribution is one
    /// destination however it is spelled: the other UNC host form, the case of the
    /// distribution's name, a doubled separator after the host, a trailing separator
    /// and a `..` component all name the running clone, so no second Git ever writes
    /// in it (`T8`).
    #[test]
    fn a_second_clone_into_a_distribution_folder_by_another_spelling_is_busy() {
        let fixture = Fixture::new();
        let pid_file = fixture.temp.0.join("git.pid");
        let slow = slow_git(&fixture, &pid_file);
        // The agent runs the stand-in Git first on its `PATH`: the clone never leaves
        // the machine and stays running until Stop.
        write_executable(
            &fixture.temp.0.join("git"),
            &format!(
                "for arg in \"$@\"; do\n\
                 \x20 case \"$arg\" in --version|version) echo 'git version 2.47.3'; exit 0;; esac\n\
                 done\n\
                 exec '{}' \"$@\"",
                slow.display()
            ),
        );
        let tools = tools_path(&fixture);
        let state =
            fixture.distribution_state(fixture.agent("agent.sh", None, Some(Path::new(&tools))));
        let plan = fixture.distribution_plan("https://git.example.invalid/owner/repo.git", "repo");
        let (started, receiver) = fixture.start(&state, plan).unwrap();
        // Running once the agent streamed Git's first progress line.
        loop {
            match receiver.recv_timeout(TIMEOUT).unwrap() {
                CloneEventDto::Phase { .. } => break,
                CloneEventDto::Output { .. } => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        for parent in [
            // A `..` component, the other host form and a trailing separator all name
            // the folder the running clone writes in.
            format!(
                "{}\\up\\..",
                wsl::unc("wsl.localhost", "Debian", &fixture.parent)
            ),
            wsl::unc("wsl$", "debian", &fixture.parent),
            format!("{}\\", wsl::unc("wsl$", "Debian", &fixture.parent)),
        ] {
            assert_code(
                fixture.start(
                    &state,
                    ClonePlanDto {
                        parent,
                        ..fixture
                            .distribution_plan("https://git.example.invalid/owner/repo.git", "repo")
                    },
                ),
                "clone_busy",
            );
        }
        // One clone ran there, and Stop left nothing of it behind.
        cancel_clone(&state, started.operation_id).unwrap();
        assert!(matches!(
            finish(&receiver).1,
            CloneFinalDto::Cancelled { .. }
        ));
        assert!(!fixture.parent.join("repo").exists());
    }

    /// The `git` the agent finds first is the disposable one, and the real
    /// `ssh-keygen` still answers fingerprints and `known_hosts` lookups.
    fn tools_path(fixture: &Fixture) -> std::ffi::OsString {
        let mut path = fixture.temp.0.as_os_str().to_owned();
        if let Some(rest) = std::env::var_os("PATH") {
            path.push(":");
            path.push(rest);
        }
        path
    }

    /// A `git` in the fixture's directory that only records that it ran.
    fn marker_git_in_path(fixture: &Fixture) -> PathBuf {
        let marker = fixture.temp.0.join("git-ran");
        write_executable(
            &fixture.temp.0.join("git"),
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
        marker
    }

    #[test]
    fn an_unknown_host_key_in_a_distribution_is_reported_and_accepted_there() {
        let fixture = Fixture::new();
        let host_key = keypair(&fixture.temp.0.join("keys"), "host");
        let known_hosts =
            fixture.ssh_environment(SSH_HOST, &[], &[presented_line(SSH_HOST, &host_key)]);
        // A host key is decided before Git: the fake `git` only records that it ran.
        let marker = marker_git_in_path(&fixture);
        let tools = tools_path(&fixture);
        let state = fixture.distribution_state(fixture.agent(
            "agent.sh",
            Some(&fixture.home),
            Some(Path::new(&tools)),
        ));
        let plan = fixture.distribution_plan(&ssh_url(), "repo");
        let (_, receiver) = fixture.start(&state, plan).unwrap();
        let (events, result) = finish(&receiver);
        let CloneFinalDto::HostKeyRequired { report } = &result else {
            panic!("not a host-key answer: {result:?}");
        };
        // The screen is told which environment an acceptance writes in, and where.
        assert_eq!(
            report.environment,
            EnvironmentDto::Wsl {
                distro: "Debian".into()
            }
        );
        assert_eq!(report.host, SSH_HOST);
        assert_eq!(report.port, SSH_PORT);
        assert_eq!(
            report
                .known_hosts
                .as_ref()
                .map(|path| path.display.as_str()),
            Some(path_string(&known_hosts).as_str())
        );
        assert_eq!(fs::read_to_string(&known_hosts).unwrap(), "");
        assert!(!marker.exists(), "git ran for an unknown host key");
        assert!(events.is_empty());
        assert!(!fixture.parent.join("repo").exists());

        // The acceptance goes to that distribution's agent and writes its own
        // `known_hosts`: this home's, never the real one.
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
        let written_line = fs::read_to_string(&known_hosts).unwrap();
        assert!(
            written_line.starts_with(&format!("[{SSH_HOST}]:{SSH_PORT} ssh-ed25519 ")),
            "{written_line}"
        );
        assert_eq!(
            accept_host_key(
                &state,
                report.environment.clone(),
                report.host.clone(),
                report.port,
                report.keys[0].key_type.clone(),
                report.keys[0].fingerprint_sha256.clone(),
            )
            .unwrap(),
            AcceptHostKeyDto::AlreadyKnown
        );
        assert_eq!(fs::read_to_string(&known_hosts).unwrap(), written_line);
    }

    #[test]
    fn a_changed_host_key_in_a_distribution_is_never_accepted() {
        let fixture = Fixture::new();
        let keys = fixture.temp.0.join("keys");
        let known = keypair(&keys, "known");
        let changed = keypair(&keys, "changed");
        let known_hosts = fixture.ssh_environment(
            SSH_HOST,
            &[known_hosts_line(SSH_HOST, SSH_PORT, &known)],
            &[presented_line(SSH_HOST, &changed)],
        );
        let marker = marker_git_in_path(&fixture);
        let tools = tools_path(&fixture);
        let state = fixture.distribution_state(fixture.agent(
            "agent.sh",
            Some(&fixture.home),
            Some(Path::new(&tools)),
        ));
        let plan = fixture.distribution_plan(&ssh_url(), "repo");
        let (_, receiver) = fixture.start(&state, plan).unwrap();
        let (_, result) = finish(&receiver);
        let CloneFinalDto::HostKeyChanged { report } = &result else {
            panic!("not a changed key: {result:?}");
        };
        assert_eq!(
            report.environment,
            EnvironmentDto::Wsl {
                distro: "Debian".into()
            }
        );
        assert!(!marker.exists(), "git ran for a changed host key");
        let before = fs::read_to_string(&known_hosts).unwrap();
        let refused = accept_host_key(
            &state,
            report.environment.clone(),
            report.host.clone(),
            report.port,
            report.keys[0].key_type.clone(),
            report.keys[0].fingerprint_sha256.clone(),
        )
        .unwrap();
        assert!(
            matches!(&refused, AcceptHostKeyDto::Refused { code, .. } if code == "clone_host_key_changed"),
            "{refused:?}"
        );
        assert_eq!(fs::read_to_string(&known_hosts).unwrap(), before);
    }
}

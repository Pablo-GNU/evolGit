//! Environment commands against a fake `wsl`: a `/bin/sh` script that prints a
//! listing (UTF-16LE, like `wsl.exe`) for `--list --verbose` and runs
//! `--distribution <name> --exec <command...>` for real, with `HOME` inside a
//! temporary directory. The Windows host is injected. The agent is the real
//! `evolgit-agent` of this machine. This is NOT WSL proof.
#![allow(clippy::unwrap_used)]

use std::{fs, path::Path, thread, time::Duration};

use evolgit_agent_client::{AgentClient, Launcher, AGENT_VERSION};
use evolgit_core::Host;

use super::{
    dto::{
        AgentStatusDto, EnableEnvironmentDto, EnvironmentDto, EnvironmentEntryDto,
        EnvironmentKindDto, EnvironmentStateDto,
    },
    environments::{
        disable_environment, enable_environment, list_environments, rescan_environments,
    },
    handlers::{close_repository, list_worktrees, open_repository, AppState, WslAgents},
    tests::{assert_code, path_string, wsl::agent_binary, TempDir},
};

const FAKE_WSL: &str = r#"state=$1; shift
if [ "$1" = "--list" ]; then
  [ -e "$state/list-fails" ] && { echo "wsl: the service is not running" >&2; exit 1; }
  [ -e "$state/gate-list" ] && { touch "$state/reached"; while [ ! -e "$state/release" ]; do sleep 0.01; done; }
  cat "$state/list.bin"
  exit 0
fi
if [ "$1" != "--distribution" ] || [ "$3" != "--exec" ]; then
  echo "unexpected wsl arguments: $*" >&2; exit 90
fi
distro=$2
shift 3
printf '%s %s\n' "$distro" "$1" >> "$state/calls.log"
export HOME="$state/home"
[ "$1" = sync ] && exit 0
if [ -e "$state/gate" ] && [ "$1" = printenv ]; then
  touch "$state/reached"
  while [ ! -e "$state/release" ]; do sleep 0.01; done
fi
exec "$@"
"#;

const LISTING: &str = "  NAME              STATE           VERSION\r\n\
    * Debian            Running         2\r\n  \
    Ubuntu-24.04      Stopped         2\r\n  \
    docker-desktop    Running         2\r\n  \
    kali-linux        Stopped         1\r\n";

fn utf16le(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

struct Fake {
    temp: TempDir,
}

impl Fake {
    fn new(listing: &str) -> Self {
        let temp = TempDir::new();
        fs::create_dir(temp.0.join("state")).unwrap();
        fs::create_dir(temp.0.join("state/home")).unwrap();
        fs::write(temp.0.join("fake-wsl.sh"), FAKE_WSL).unwrap();
        let fake = Self { temp };
        fake.list(listing);
        fake
    }

    fn state(&self) -> std::path::PathBuf {
        self.temp.0.join("state")
    }

    fn list(&self, listing: &str) {
        fs::write(self.state().join("list.bin"), utf16le(listing)).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.state().join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn installed_agent(&self) -> std::path::PathBuf {
        self.state().join(format!(
            "home/.local/share/evolgit/agent/{AGENT_VERSION}/evolgit-agent"
        ))
    }

    /// A Windows host whose `wsl.exe` is the fake, with the real agent bundled.
    fn app(&self) -> AppState {
        self.app_with_bundle(agent_binary())
    }

    fn app_with_bundle(&self, bundle: impl Into<std::path::PathBuf>) -> AppState {
        AppState::default()
            .with_host(Host::Windows)
            .with_wsl_program("/bin/sh", [self.temp.0.join("fake-wsl.sh"), self.state()])
            .with_agent_bundle(bundle)
    }
}

fn names(entries: &[EnvironmentEntryDto]) -> Vec<&str> {
    entries.iter().map(|entry| entry.name.as_str()).collect()
}

fn entry<'a>(entries: &'a [EnvironmentEntryDto], name: &str) -> &'a EnvironmentEntryDto {
    entries.iter().find(|entry| entry.name == name).unwrap()
}

fn unc(distro: &str, path: &Path) -> String {
    format!(
        r"\\wsl.localhost\{distro}{}",
        path_string(path).replace('/', r"\")
    )
}

/// Plans, then confirms with the token the plan returned.
fn enable(state: &AppState, name: &str) -> EnvironmentEntryDto {
    let EnableEnvironmentDto::Plan { confirmation, .. } =
        enable_environment(state, name.into(), None).unwrap()
    else {
        panic!("expected a plan");
    };
    match enable_environment(state, name.into(), Some(confirmation)).unwrap() {
        EnableEnvironmentDto::Enabled { environment } => environment,
        other => panic!("expected the environment, got {other:?}"),
    }
}

#[test]
fn windows_lists_itself_and_the_distributions_hiding_tool_owned_ones() {
    let fake = Fake::new(LISTING);
    let state = fake.app();

    let entries = list_environments(&state, false).unwrap();

    assert_eq!(
        names(&entries),
        ["Windows", "Debian", "Ubuntu-24.04", "kali-linux"]
    );
    let windows = &entries[0];
    assert_eq!(windows.kind, EnvironmentKindDto::Native);
    assert!(windows.enabled && windows.agent.is_none() && windows.wsl_version.is_none());
    let debian = entry(&entries, "Debian");
    assert_eq!(debian.kind, EnvironmentKindDto::Wsl);
    assert_eq!(debian.state, EnvironmentStateDto::Running);
    assert_eq!(debian.wsl_version, Some(2));
    assert!(debian.is_default && !debian.enabled);
    assert_eq!(debian.agent, Some(AgentStatusDto::NotEnabled));
    let ubuntu = entry(&entries, "Ubuntu-24.04");
    assert_eq!(ubuntu.state, EnvironmentStateDto::Stopped);
    assert!(!ubuntu.is_default);
    assert_eq!(entry(&entries, "kali-linux").wsl_version, Some(1));

    let all = list_environments(&state, true).unwrap();
    assert_eq!(
        names(&all),
        [
            "Windows",
            "Debian",
            "Ubuntu-24.04",
            "docker-desktop",
            "kali-linux"
        ]
    );
    // Listing never runs anything inside a distribution.
    assert!(fake.calls().is_empty());
}

#[test]
fn a_linux_host_has_only_linux_and_never_runs_wsl() {
    let fake = Fake::new(LISTING);
    let marker = fake.temp.0.join("ran");
    let state = AppState::default()
        .with_host(Host::Linux)
        .with_wsl_program("/bin/sh", [fake.temp.0.join("fake-wsl.sh"), fake.state()]);
    fs::write(
        fake.temp.0.join("fake-wsl.sh"),
        format!("touch '{}'\n", marker.display()),
    )
    .unwrap();

    for entries in [
        list_environments(&state, true).unwrap(),
        rescan_environments(&state, true).unwrap(),
    ] {
        assert_eq!(names(&entries), ["Linux"]);
        assert_eq!(entries[0].kind, EnvironmentKindDto::Native);
        assert!(entries[0].enabled);
    }
    assert_code(
        enable_environment(&state, "Debian".into(), None),
        "wsl_unavailable",
    );
    assert!(!marker.exists(), "wsl was run on a Linux host");
}

#[test]
fn the_list_is_the_last_detection_and_rescan_runs_it_again() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    assert_eq!(list_environments(&state, false).unwrap().len(), 4);

    fake.list("  NAME      STATE           VERSION\r\n* Debian    Running         2\r\n");
    assert_eq!(list_environments(&state, false).unwrap().len(), 4);
    let entries = rescan_environments(&state, false).unwrap();
    assert_eq!(names(&entries), ["Windows", "Debian"]);
    assert_eq!(list_environments(&state, false).unwrap().len(), 2);
}

#[test]
fn a_failing_or_unreadable_listing_is_an_explicit_error() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    fs::write(fake.state().join("list-fails"), "").unwrap();
    let error = list_environments(&state, false).unwrap_err();
    assert_eq!(error.code, "wsl_unavailable");
    assert!(
        error.message.contains("service is not running"),
        "{}",
        error.message
    );

    fs::remove_file(fake.state().join("list-fails")).unwrap();
    fs::write(fake.state().join("list.bin"), [0xFF, 0xFE, 0x41]).unwrap();
    assert_code(rescan_environments(&state, false), "wsl_unavailable");

    let missing = AppState::default()
        .with_host(Host::Windows)
        .with_wsl_program("/evolgit-no-such-wsl", Vec::<String>::new());
    assert_code(list_environments(&missing, false), "wsl_unavailable");
}

#[test]
fn enabling_without_confirmation_returns_the_plan_and_does_nothing() {
    let fake = Fake::new(LISTING);
    let state = fake.app();

    let stopped = enable_environment(&state, "ubuntu-24.04".into(), None).unwrap();
    let running = enable_environment(&state, "Debian".into(), None).unwrap();

    let EnableEnvironmentDto::Plan {
        distro,
        will_start,
        agent_version,
        agent_path,
        confirmation,
    } = stopped
    else {
        panic!("expected a plan");
    };
    // The detected spelling, whatever the caller typed.
    assert_eq!(distro, "Ubuntu-24.04");
    assert!(will_start);
    assert_eq!(agent_version, AGENT_VERSION);
    assert_eq!(
        agent_path,
        format!("~/.local/share/evolgit/agent/{AGENT_VERSION}/evolgit-agent")
    );
    assert!(!confirmation.is_empty());
    assert!(matches!(
        running,
        EnableEnvironmentDto::Plan {
            will_start: false,
            ..
        }
    ));
    // Nothing ran in any distribution and nothing was enabled.
    assert!(fake.calls().is_empty());
    assert!(!fake.state().join("home/.local").exists());
    let entries = list_environments(&state, false).unwrap();
    assert!(entries[1..].iter().all(|entry| !entry.enabled));
}

#[test]
fn only_the_confirmation_a_plan_returned_installs_and_only_once() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    let ask = |name: &str, confirmation: Option<&str>| {
        enable_environment(&state, name.into(), confirmation.map(str::to_owned)).unwrap()
    };
    let token = |outcome: EnableEnvironmentDto| match outcome {
        EnableEnvironmentDto::Plan { confirmation, .. } => confirmation,
        other => panic!("expected a plan, got {other:?}"),
    };
    let first = token(ask("Debian", None));

    // Not a token, a made-up one, another distribution's: each is a plan again.
    let other = token(ask("Ubuntu-24.04", None));
    for wrong in ["", "confirm-999", "true", other.as_str()] {
        assert!(matches!(
            ask("Debian", Some(wrong)),
            EnableEnvironmentDto::Plan { .. }
        ));
    }
    assert!(fake.calls().is_empty());

    // Every plan replaces the distribution's pending token, so `first` is stale
    // by now, and answering it is a plan too, with the token that works.
    let latest = token(ask("Debian", Some(&first)));
    assert!(fake.calls().is_empty());

    assert!(matches!(
        ask("Debian", Some(&latest)),
        EnableEnvironmentDto::Enabled { .. }
    ));
    assert!(!fake.calls().is_empty());
    // Single use.
    assert!(matches!(
        ask("Debian", Some(&latest)),
        EnableEnvironmentDto::Plan { .. }
    ));
}

#[test]
fn confirming_installs_the_agent_starts_it_and_serves_the_distribution() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = fake.app();
    // Before: the path is not the agent's. (This machine cannot read a UNC path
    // natively; what matters is that nothing ran in the distribution.)
    assert!(open_repository(&state, unc("Debian", &main)).is_err());
    assert!(fake.calls().is_empty());

    let enabled = enable(&state, "debian");

    assert_eq!(enabled.name, "Debian");
    assert!(enabled.enabled);
    assert_eq!(enabled.agent, Some(AgentStatusDto::Ready));
    let agent = fake.installed_agent();
    assert!(agent.is_file(), "{} was not installed", agent.display());
    assert!(fake.calls().iter().all(|call| call.starts_with("Debian ")));
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(entry(&entries, "Debian").agent, Some(AgentStatusDto::Ready));
    assert!(entry(&entries, "Debian").enabled);
    assert_eq!(
        entry(&entries, "Ubuntu-24.04").agent,
        Some(AgentStatusDto::NotEnabled)
    );

    let opened = open_repository(&state, unc("Debian", &main)).unwrap();
    assert_eq!(
        opened.environment,
        EnvironmentDto::Wsl {
            distro: "Debian".into()
        }
    );
    assert!(opened.warnings.is_empty());
    assert_eq!(list_worktrees(&state, opened.id).unwrap().len(), 1);
}

#[test]
fn a_failed_install_enables_nothing() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let not_an_agent = temp.0.join("evolgit-agent");
    fs::write(&not_an_agent, "#!/bin/sh\nexit 1\n").unwrap();
    let state = fake.app_with_bundle(&not_an_agent);

    let EnableEnvironmentDto::Plan { confirmation, .. } =
        enable_environment(&state, "Debian".into(), None).unwrap()
    else {
        panic!("expected a plan");
    };
    assert_code(
        enable_environment(&state, "Debian".into(), Some(confirmation)),
        "agent_failed",
    );

    assert!(!fake.installed_agent().exists());
    let entries = list_environments(&state, false).unwrap();
    assert!(!entry(&entries, "Debian").enabled);
    assert_eq!(
        entry(&entries, "Debian").agent,
        Some(AgentStatusDto::NotEnabled)
    );
}

#[test]
fn a_missing_bundle_and_an_unknown_distribution_say_so_before_anything_runs() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    assert_code(
        enable_environment(&state, "NoSuchDistro".into(), None),
        "distro_not_found",
    );
    let no_bundle = fake.app_with_bundle("/evolgit-no-such-agent");
    assert_code(
        enable_environment(&no_bundle, "Debian".into(), None),
        "agent_failed",
    );
    assert!(fake.calls().is_empty());
}

#[test]
fn disabling_revokes_open_repositories_and_leaves_the_agent_installed() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = fake.app();
    enable(&state, "Debian");
    enable(&state, "Ubuntu-24.04");
    let via_agent = open_repository(&state, unc("Debian", &main)).unwrap();
    let elsewhere = open_repository(&state, unc("Ubuntu-24.04", &main)).unwrap();
    assert!(list_worktrees(&state, via_agent.id.clone()).is_ok());

    disable_environment(&state, "DEBIAN".into()).unwrap();

    // Follow-up R1-001: the open handle does not outlive its environment.
    assert_code(
        list_worktrees(&state, via_agent.id.clone()),
        "unknown_repository",
    );
    assert_code(close_repository(&state, via_agent.id), "unknown_repository");
    // Another distribution's repositories are untouched.
    assert!(list_worktrees(&state, elsewhere.id).is_ok());
    // S3: the agent stays installed.
    assert!(fake.installed_agent().is_file());
    let entries = list_environments(&state, false).unwrap();
    assert!(!entry(&entries, "Debian").enabled);
    assert_eq!(
        entry(&entries, "Debian").agent,
        Some(AgentStatusDto::NotEnabled)
    );
    // The path is no longer the agent's, and nothing is enabled silently: it
    // fails like any WSL path whose distribution is not enabled.
    let expected = open_repository(
        &AppState::default().with_host(Host::Windows),
        unc("Debian", &main),
    )
    .unwrap_err();
    assert_eq!(
        open_repository(&state, unc("Debian", &main)).unwrap_err(),
        expected
    );
    // Disabling twice, or something never enabled, changes nothing.
    disable_environment(&state, "Debian".into()).unwrap();
    disable_environment(&state, "Ubuntu-24.04".into()).unwrap();
}

#[test]
fn enabling_again_replaces_the_client_and_revokes_the_handles_of_the_old_one() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = fake.app();
    enable(&state, "Debian");
    let old = open_repository(&state, unc("Debian", &main)).unwrap();

    let again = enable(&state, "Debian");

    assert_eq!(again.agent, Some(AgentStatusDto::Ready));
    assert_code(list_worktrees(&state, old.id), "unknown_repository");
    let fresh = open_repository(&state, unc("Debian", &main)).unwrap();
    assert!(list_worktrees(&state, fresh.id).is_ok());
}

#[test]
fn an_enabled_distribution_that_stopped_being_detected_stays_listed_so_it_can_be_disabled() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    enable(&state, "Debian");
    fake.list(
        "  NAME              STATE           VERSION\r\n* Ubuntu-24.04      Stopped         2\r\n",
    );

    let entries = rescan_environments(&state, false).unwrap();

    assert_eq!(names(&entries), ["Windows", "Ubuntu-24.04", "Debian"]);
    assert!(entry(&entries, "Debian").enabled);
    assert_eq!(entry(&entries, "Debian").state, EnvironmentStateDto::Other);
    disable_environment(&state, "Debian".into()).unwrap();
    assert_eq!(
        names(&rescan_environments(&state, false).unwrap()),
        ["Windows", "Ubuntu-24.04"]
    );
}

#[test]
fn an_enabled_tool_owned_distribution_that_is_no_longer_detected_is_listed_only_on_request() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    enable(&state, "docker-desktop");
    fake.list(
        "  NAME              STATE           VERSION\r\n* Debian            Running         2\r\n",
    );

    assert!(!names(&rescan_environments(&state, false).unwrap()).contains(&"docker-desktop"));
    let entries = rescan_environments(&state, true).unwrap();
    assert!(entry(&entries, "docker-desktop").enabled);
    disable_environment(&state, "docker-desktop".into()).unwrap();
    assert!(!names(&rescan_environments(&state, true).unwrap()).contains(&"docker-desktop"));
}

#[test]
fn tool_owned_distributions_are_listed_only_on_request_even_when_enabled() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    enable(&state, "docker-desktop");
    assert!(!names(&list_environments(&state, false).unwrap()).contains(&"docker-desktop"));
    assert!(entry(&list_environments(&state, true).unwrap(), "docker-desktop").enabled);
}

#[test]
fn the_agent_status_tells_install_needed_from_failed() {
    let fake = Fake::new(LISTING);
    let script = |name: &str, body: &str| {
        let path = fake.temp.0.join(name);
        fs::write(&path, body).unwrap();
        AgentClient::new(Launcher::new("/bin/sh", [path]))
            .with_timeouts(Duration::from_secs(5), Duration::from_secs(5))
    };
    let agents = WslAgents::default();
    agents.enable(
        "Debian",
        script("debian.sh", "echo '<3>WSL (1 - Relay) ERROR: CreateProcessCommon:818: execvpe(/x) failed: No such file or directory' >&2\nexit 1\n"),
    );
    agents.enable(
        "Ubuntu-24.04",
        script("ubuntu.sh", "echo 'it broke' >&2\nexit 1\n"),
    );
    agents.enable("kali-linux", script("kali.sh", "exit 0\n"));
    let state = fake.app().with_wsl_agents(agents);
    // The first use of each is what finds out.
    for distro in ["Debian", "Ubuntu-24.04", "kali-linux"] {
        let _ = open_repository(&state, format!(r"\\wsl.localhost\{distro}\home\u\repo"));
    }

    let entries = list_environments(&state, false).unwrap();

    assert_eq!(
        entry(&entries, "Debian").agent,
        Some(AgentStatusDto::InstallNeeded)
    );
    let Some(AgentStatusDto::Failed { code, message }) = &entry(&entries, "Ubuntu-24.04").agent
    else {
        panic!("{:?}", entry(&entries, "Ubuntu-24.04").agent);
    };
    assert_eq!(code, "agent_failed");
    assert!(message.contains("it broke"), "{message}");
    assert!(matches!(
        entry(&entries, "kali-linux").agent,
        Some(AgentStatusDto::Failed { .. })
    ));
}

#[test]
fn a_distribution_being_enabled_is_starting_and_cannot_be_enabled_twice_at_once() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = fake.app();
    list_environments(&state, false).unwrap();
    fs::write(fake.state().join("gate"), "").unwrap();
    let EnableEnvironmentDto::Plan { confirmation, .. } =
        enable_environment(&state, "Debian".into(), None).unwrap()
    else {
        panic!("expected a plan");
    };

    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let enabling =
            scope.spawn(|| enable_environment(&state, "Debian".into(), Some(confirmation)));
        wait_for(&fake.state().join("reached"));

        let entries = list_environments(&state, false).unwrap();
        assert_eq!(
            entry(&entries, "Debian").agent,
            Some(AgentStatusDto::Starting)
        );
        // Not routable yet.
        assert!(open_repository(&state, unc("Debian", &main)).is_err());
        let EnableEnvironmentDto::Plan {
            confirmation: second,
            ..
        } = enable_environment(&state, "Debian".into(), None).unwrap()
        else {
            panic!("expected a plan");
        };
        let error = enable_environment(&state, "Debian".into(), Some(second)).unwrap_err();
        assert_eq!(error.code, "agent_failed");
        assert!(
            error.message.contains("already being enabled"),
            "{}",
            error.message
        );

        fs::write(fake.state().join("release"), "").unwrap();
        assert!(matches!(
            enabling.join().unwrap().unwrap(),
            EnableEnvironmentDto::Enabled { .. }
        ));
    });

    let entries = list_environments(&state, false).unwrap();
    assert_eq!(entry(&entries, "Debian").agent, Some(AgentStatusDto::Ready));
}

#[test]
fn confirmations_are_unguessable_and_a_counter_style_guess_is_refused() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    let plan = |name: &str| match enable_environment(&state, name.into(), None).unwrap() {
        EnableEnvironmentDto::Plan { confirmation, .. } => confirmation,
        other => panic!("expected a plan, got {other:?}"),
    };

    let (first, second, other) = (plan("Debian"), plan("Debian"), plan("Ubuntu-24.04"));

    // 128 bits from the OS, as 32 hexadecimal digits; never the same twice.
    for token in [&first, &second, &other] {
        assert_eq!(token.len(), 32, "{token}");
        assert!(
            token.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "{token}"
        );
    }
    assert!(first != second && second != other);

    // Ask for a plan, ignore the answer, guess what the first tokens used to be.
    for guess in ["confirm-1", "confirm-2", "confirm-3", "1", "0"] {
        plan("Debian");
        let outcome = enable_environment(&state, "Debian".into(), Some(guess.into())).unwrap();
        assert!(
            matches!(outcome, EnableEnvironmentDto::Plan { .. }),
            "{guess} enabled Debian"
        );
    }
    assert!(fake.calls().is_empty());
    let entries = list_environments(&state, false).unwrap();
    assert!(!entry(&entries, "Debian").enabled);
}

/// Lets a gated command go even when an assertion fails first.
struct Release(std::path::PathBuf);

impl Drop for Release {
    fn drop(&mut self) {
        let _ = fs::write(&self.0, "");
    }
}

#[test]
fn disabling_while_the_agent_is_being_installed_wins() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = fake.app();
    list_environments(&state, false).unwrap();
    fs::write(fake.state().join("gate"), "").unwrap();
    let EnableEnvironmentDto::Plan { confirmation, .. } =
        enable_environment(&state, "Debian".into(), None).unwrap()
    else {
        panic!("expected a plan");
    };

    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let enabling =
            scope.spawn(|| enable_environment(&state, "Debian".into(), Some(confirmation)));
        wait_for(&fake.state().join("reached"));

        disable_environment(&state, "debian".into()).unwrap();
        fs::write(fake.state().join("release"), "").unwrap();

        // The enabling ends without enabling anything, and says why.
        let error = enabling.join().unwrap().unwrap_err();
        assert_eq!(error.code, "agent_failed");
        assert!(error.message.contains("disabled"), "{}", error.message);
    });

    let entries = list_environments(&state, false).unwrap();
    assert!(!entry(&entries, "Debian").enabled);
    assert_eq!(
        entry(&entries, "Debian").agent,
        Some(AgentStatusDto::NotEnabled)
    );
    // Not routable, and S3: the agent that was installed stays installed.
    assert!(open_repository(&state, unc("Debian", &main)).is_err());
    assert!(fake.installed_agent().is_file());
    // A later enabling is a fresh one: the disabling does not stick to it.
    fs::remove_file(fake.state().join("gate")).unwrap();
    assert!(enable(&state, "Debian").enabled);
}

/// A shell script that behaves like an agent: answers `hello` with `protocol`.
fn old_agent(protocol: u32) -> String {
    format!(
        "#!/bin/sh\nread -r line\nid=$(printf '%s' \"$line\" | sed 's/.*\"id\":\\([0-9][0-9]*\\).*/\\1/')\n\
         printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"agentVersion\":\"{AGENT_VERSION}\",\"protocolVersion\":{protocol}}}}}\\n' \"$id\"\n\
         while read -r _; do :; done\n"
    )
}

#[test]
fn an_agent_of_the_previous_protocol_is_not_installed_and_never_enabled() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let bundle = temp.0.join("evolgit-agent");
    fs::write(&bundle, old_agent(1)).unwrap();
    let state = fake.app_with_bundle(&bundle);
    let EnableEnvironmentDto::Plan { confirmation, .. } =
        enable_environment(&state, "Debian".into(), None).unwrap()
    else {
        panic!("expected a plan");
    };

    assert_code(
        enable_environment(&state, "Debian".into(), Some(confirmation)),
        "protocol_mismatch",
    );

    assert!(!fake.installed_agent().exists());
    let entries = list_environments(&state, false).unwrap();
    assert!(!entry(&entries, "Debian").enabled);
}

#[test]
fn an_installed_agent_of_the_previous_protocol_needs_to_be_installed_again() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let path = temp.0.join("old-agent.sh");
    fs::write(&path, old_agent(1)).unwrap();
    let agents = WslAgents::default();
    agents.enable(
        "Debian",
        AgentClient::new(Launcher::new("/bin/sh", [&path]))
            .with_timeouts(Duration::from_secs(5), Duration::from_secs(5)),
    );
    let state = fake.app().with_wsl_agents(agents);
    // The first use is what finds out; it does not fail as a missing field.
    assert_code(
        open_repository(&state, r"\\wsl.localhost\Debian\home\u\repo".into()),
        "protocol_mismatch",
    );

    let entries = list_environments(&state, false).unwrap();

    assert_eq!(
        entry(&entries, "Debian").agent,
        Some(AgentStatusDto::InstallNeeded)
    );
}

#[test]
fn a_repository_that_finishes_opening_after_its_distribution_was_disabled_is_refused_and_closed() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let (reached, release) = (temp.0.join("reached"), temp.0.join("release"));
    let (result, closed) = (temp.0.join("result.json"), temp.0.join("closed.json"));
    // One line, as the agent writes it.
    let dto: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/ipc/repository-main.json"
    ))
    .unwrap();
    fs::write(&result, dto.to_string()).unwrap();
    let reply = r#"printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n'"#;
    let id = r#"$(printf '%s' "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')"#;
    let body = format!(
        "read -r line\n{reply} \"{id}\" '{{\"agentVersion\":\"0\",\"protocolVersion\":2}}'\n\
         read -r line\ntouch '{reached}'\nwhile [ ! -e '{release}' ]; do sleep 0.01; done\n\
         {reply} \"{id}\" \"$(cat '{result}')\"\n\
         read -r line\nprintf '%s\\n' \"$line\" > '{closed}'\n{reply} \"{id}\" null\nread -r line\n",
        reached = reached.display(),
        release = release.display(),
        result = result.display(),
        closed = closed.display(),
    );
    let script = temp.0.join("agent.sh");
    fs::write(&script, body).unwrap();
    let agents = WslAgents::default();
    agents.enable(
        "Debian",
        AgentClient::new(Launcher::new("/bin/sh", [&script]))
            .with_timeouts(Duration::from_secs(10), Duration::from_secs(10)),
    );
    let state = fake.app().with_wsl_agents(agents);

    thread::scope(|scope| {
        let _release = Release(release.clone());
        let opening =
            scope.spawn(|| open_repository(&state, r"\\wsl.localhost\Debian\home\u\repo".into()));
        wait_for(&reached);
        disable_environment(&state, "Debian".into()).unwrap();
        fs::write(&release, "").unwrap();

        // The code a distribution that is not enabled gets, with its own words.
        let error = opening.join().unwrap().unwrap_err();
        assert_eq!(error.code, "agent_failed");
        assert!(error.message.contains("opening"), "{}", error.message);
    });

    // Nothing was registered, and the agent was told to drop its handle.
    assert_code(list_worktrees(&state, "r1".into()), "unknown_repository");
    let request: serde_json::Value =
        serde_json::from_str(fs::read_to_string(&closed).unwrap().trim()).unwrap();
    assert_eq!(request["method"], "close_repository");
}

fn wait_for(path: &Path) {
    let sleep = || thread::sleep(Duration::from_millis(10));
    assert!(
        (0..1000).any(|_| path.exists() || (sleep(), false).1),
        "{path:?} never appeared"
    );
}

/// Asks to enable Debian and expects a plan: its confirmation and `will_start`.
fn plan(state: &AppState, token: Option<String>) -> (String, bool) {
    match enable_environment(state, "Debian".into(), token).unwrap() {
        EnableEnvironmentDto::Plan {
            confirmation,
            will_start,
            ..
        } => (confirmation, will_start),
        other => panic!("expected a plan, got {other:?}"),
    }
}

#[test]
fn a_confirmation_never_starts_a_distribution_the_plan_said_it_would_not() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    let (confirmation, will_start) = plan(&state, None);
    assert!(!will_start);
    fake.list(&LISTING.replacen("Running", "Stopped", 1));
    assert!(plan(&state, Some(confirmation)).1);
    assert!(fake.calls().is_empty());
}

#[test]
fn replacing_a_client_revokes_only_the_handles_of_the_retired_one() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = fake.app();
    enable(&state, "Debian");
    let old = open_repository(&state, unc("Debian", &main)).unwrap();
    let new_client = AgentClient::new(Launcher::new(agent_binary(), ["--stdio"]));
    state.wsl.enable("Debian", new_client);
    let new = open_repository(&state, unc("Debian", &main)).unwrap();
    state.revoke("Debian").unwrap();
    assert_code(list_worktrees(&state, old.id), "unknown_repository");
    assert!(list_worktrees(&state, new.id).is_ok());
}

#[test]
fn enabling_a_stopped_distribution_reports_it_running() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    let running = EnvironmentStateDto::Running;
    assert_eq!(enable(&state, "Ubuntu-24.04").state, running);
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(entry(&entries, "Ubuntu-24.04").state, running);
}

#[test]
fn disabling_at_any_point_of_a_confirmed_call_wins() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    let (stale, _) = plan(&state, None);
    disable_environment(&state, "Debian".into()).unwrap();
    let (confirmation, _) = plan(&state, Some(stale));
    fs::write(fake.state().join("gate-list"), "").unwrap();
    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let enabling =
            scope.spawn(|| enable_environment(&state, "Debian".into(), Some(confirmation)));
        wait_for(&fake.state().join("reached"));
        disable_environment(&state, "Debian".into()).unwrap();
        fs::write(fake.state().join("release"), "").unwrap();
        let error = enabling.join().unwrap().unwrap_err();
        assert!(error.message.contains("disabled"));
    });
    assert!(fake.calls().is_empty(), "something ran in the distribution");
    let entries = list_environments(&state, false).unwrap();
    assert!(!entry(&entries, "Debian").enabled);
}

#[test]
fn a_recoverable_error_before_the_install_keeps_the_confirmation() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let bundle = temp.0.join("evolgit-agent");
    fs::copy(agent_binary(), &bundle).unwrap();
    let state = fake.app_with_bundle(&bundle);
    let (confirmation, _) = plan(&state, None);

    // The bundle cannot be opened, then the listing fails: neither is the user's doing.
    fs::rename(&bundle, temp.0.join("moved")).unwrap();
    let token = Some(confirmation.clone());
    assert_code(
        enable_environment(&state, "Debian".into(), token.clone()),
        "agent_failed",
    );
    fs::rename(temp.0.join("moved"), &bundle).unwrap();
    fs::write(fake.state().join("list-fails"), "").unwrap();
    assert_code(
        enable_environment(&state, "Debian".into(), token.clone()),
        "wsl_unavailable",
    );
    fs::remove_file(fake.state().join("list-fails")).unwrap();

    // The same confirmation still works, once.
    let outcome = enable_environment(&state, "Debian".into(), token.clone()).unwrap();
    assert!(matches!(outcome, EnableEnvironmentDto::Enabled { .. }));
    assert!(matches!(
        enable_environment(&state, "Debian".into(), token).unwrap(),
        EnableEnvironmentDto::Plan { .. }
    ));
}

#[test]
fn a_rescan_during_the_install_is_not_overwritten_by_the_inferred_running_state() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    list_environments(&state, false).unwrap();
    fs::write(fake.state().join("gate"), "").unwrap();
    let EnableEnvironmentDto::Plan { confirmation, .. } =
        enable_environment(&state, "Ubuntu-24.04".into(), None).unwrap()
    else {
        panic!("expected a plan");
    };
    let stopped = EnvironmentStateDto::Stopped;
    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let enabling =
            scope.spawn(|| enable_environment(&state, "Ubuntu-24.04".into(), Some(confirmation)));
        wait_for(&fake.state().join("reached"));
        // The distribution is still stopped as far as this listing can tell.
        let entries = rescan_environments(&state, false).unwrap();
        assert_eq!(entry(&entries, "Ubuntu-24.04").state, stopped);
        fs::write(fake.state().join("release"), "").unwrap();
        assert!(enabling.join().unwrap().is_ok());
    });
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(entry(&entries, "Ubuntu-24.04").state, stopped);
}

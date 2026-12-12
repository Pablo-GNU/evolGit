//! Environment commands against a fake `wsl`: a `/bin/sh` script that prints a
//! listing (UTF-16LE, like `wsl.exe`) for `--list --verbose` and runs
//! `--distribution <name> --exec <command...>` for real, with `HOME` inside a
//! temporary directory. The Windows host is injected. The agent is the real
//! `evolgit-agent` of this machine. This is NOT WSL proof.
#![allow(clippy::unwrap_used)]

use std::{fs, path::Path, sync::Arc, thread, time::Duration};

use evolgit_agent_client::{AgentBundle, AgentClient, Launcher, AGENT_VERSION};
use evolgit_core::Host;

use super::{
    dto::{
        AgentStatusDto, EnableEnvironmentDto, EnvironmentDto, EnvironmentEntryDto,
        EnvironmentKindDto, EnvironmentStateDto, GitDto, InstallAgentDto,
    },
    environments::{
        disable_environment, enable_environment, install_agent, list_environments,
        rescan_environments,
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
printf '%s\n' "$*" >> "$state/args.log"
export HOME="$state/home"
[ "$1" = sync ] && exit 0
[ -e "$state/probe-fails" ] && [ "$1" = printenv ] && { echo "wsl: could not run printenv" >&2; exit 1; }
[ -e "$state/fail-$1" ] && { echo "$1: it failed" >&2; exit 1; }
# Starting the installed agent fails; the installer's own probe of the staged file does not.
case "$1" in */evolgit-agent)
  [ -e "$state/fail-launch" ] && { read -r _; echo "launch: it failed" >&2; exit 1; }
  # Launches fail once this many have succeeded (the installer's own probe is one).
  [ -e "$state/fail-launch-after" ] && { n=$(cat "$state/launches" 2>/dev/null || echo 0); echo $((n + 1)) > "$state/launches"; [ "$n" -ge "$(cat "$state/fail-launch-after")" ] && { echo "launch: it failed" >&2; exit 1; }; }
  [ -e "$state/gate-launch" ] && { touch "$state/reached-launch"; while [ ! -e "$state/release-launch" ]; do sleep 0.01; done; } ;;
esac
# The gate holds the printenv of the distribution it names, or of any if it is empty.
if [ -e "$state/gate" ] && [ "$1" = printenv ] && { [ ! -s "$state/gate" ] || [ "$distro" = "$(cat "$state/gate")" ]; }; then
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

/// A state in which `name` has a client that did not come from
/// `enable_environment`, running `script` (`/bin/sh` runs it).
fn with_client(fake: &Fake, name: &str, script: &str) -> AppState {
    let agents = WslAgents::default();
    agents.enable(name, scripted_client(fake, name, script));
    fake.app().with_wsl_agents(agents)
}

fn scripted_client(fake: &Fake, name: &str, script: &str) -> AgentClient {
    let path = fake.temp.0.join(format!("{name}-agent.sh"));
    fs::write(&path, script).unwrap();
    AgentClient::new(Launcher::new("/bin/sh", [path]))
        .with_timeouts(Duration::from_secs(5), Duration::from_secs(5))
}

/// A script that answers `hello` with `result` and then waits for EOF.
fn agent_saying(result: &str) -> String {
    format!(
        "#!/bin/sh\nread -r line\nid=$(printf '%s' \"$line\" | sed 's/.*\"id\":\\([0-9][0-9]*\\).*/\\1/')\n\
         printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{result}}}\\n' \"$id\"\n\
         while read -r _; do :; done\n"
    )
}

const GIT_2_47: &str = r#"{"version":"git version 2.47.3","supportsPathFormatAbsolute":true,"supportsWorktreeListZ":true}"#;

fn git_2_47() -> GitDto {
    GitDto {
        version: "git version 2.47.3".into(),
        supports_path_format_absolute: true,
        supports_worktree_list_z: true,
    }
}

/// Nothing known about the agent of this entry: no Git, no version, no update flag.
fn assert_unknown_agent(entry: &EnvironmentEntryDto) {
    assert_eq!(entry.git, None, "{}", entry.name);
    assert_eq!(entry.agent_version, None, "{}", entry.name);
    assert_eq!(entry.agent_update_available, None, "{}", entry.name);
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
    // Running, but listing never looks inside a distribution: not checked.
    assert_eq!(debian.agent, Some(AgentStatusDto::NotChecked));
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
    // Listing runs nothing inside any distribution.
    assert!(fake.calls().is_empty());
}

#[test]
fn a_ready_agent_reports_its_git_and_version_and_an_older_one_has_an_update_available() {
    let fake = Fake::new(LISTING);
    let current =
        format!(r#"{{"agentVersion":"{AGENT_VERSION}","protocolVersion":5,"git":{GIT_2_47}}}"#);
    let older = format!(r#"{{"agentVersion":"0.0.0-older","protocolVersion":5,"git":{GIT_2_47}}}"#);
    let agents = WslAgents::default();
    agents.enable(
        "Debian",
        scripted_client(&fake, "Debian", &agent_saying(&current)),
    );
    agents.enable(
        "Ubuntu-24.04",
        scripted_client(&fake, "Ubuntu-24.04", &agent_saying(&older)),
    );
    let state = fake.app().with_wsl_agents(agents);
    for name in ["Debian", "Ubuntu-24.04"] {
        state.wsl.get(name).unwrap().ensure_started().unwrap();
    }

    let entries = list_environments(&state, false).unwrap();

    let debian = entry(&entries, "Debian");
    assert_eq!(debian.agent, Some(AgentStatusDto::Ready));
    assert_eq!(debian.git, Some(git_2_47()));
    assert_eq!(debian.agent_version.as_deref(), Some(AGENT_VERSION));
    assert_eq!(debian.agent_update_available, Some(false));
    let ubuntu = entry(&entries, "Ubuntu-24.04");
    assert_eq!(ubuntu.git, Some(git_2_47()));
    assert_eq!(ubuntu.agent_version.as_deref(), Some("0.0.0-older"));
    assert_eq!(ubuntu.agent_update_available, Some(true));
    // Not enabled, nothing installed by this app: nothing is known, nothing guessed.
    assert_unknown_agent(entry(&entries, "kali-linux"));
    assert_unknown_agent(&entries[0]);
    // Reading it ran nothing in any distribution.
    assert!(fake.calls().is_empty());
}

#[test]
fn enabling_with_the_real_agent_reports_its_git_and_the_installed_version() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    let before = list_environments(&state, false).unwrap();
    assert_unknown_agent(entry(&before, "Debian"));

    let enabled = enable(&state, "Debian");

    for debian in [
        enabled,
        entry(&list_environments(&state, false).unwrap(), "Debian").clone(),
    ] {
        assert!(debian
            .git
            .as_ref()
            .is_some_and(|git| git.version.starts_with("git version ")));
        assert_eq!(debian.agent_version.as_deref(), Some(AGENT_VERSION));
        assert_eq!(debian.agent_update_available, Some(false));
    }
}

#[test]
fn an_agent_that_is_not_ready_has_no_git_and_a_hello_without_git_has_none() {
    let fake = Fake::new(LISTING);
    let no_git = format!(r#"{{"agentVersion":"{AGENT_VERSION}","protocolVersion":5}}"#);
    let agents = WslAgents::default();
    agents.enable(
        "Debian",
        scripted_client(&fake, "Debian", &agent_saying(&no_git)),
    );
    agents.enable(
        "Ubuntu-24.04",
        scripted_client(&fake, "Ubuntu-24.04", "exit 0\n"),
    );
    let state = fake.app().with_wsl_agents(agents);
    state.wsl.get("Debian").unwrap().ensure_started().unwrap();
    assert!(state
        .wsl
        .get("Ubuntu-24.04")
        .unwrap()
        .ensure_started()
        .is_err());

    let entries = list_environments(&state, false).unwrap();

    // An older agent: its version is known, its Git is not.
    let debian = entry(&entries, "Debian");
    assert_eq!(debian.agent, Some(AgentStatusDto::Ready));
    assert_eq!(debian.git, None);
    assert_eq!(debian.agent_version.as_deref(), Some(AGENT_VERSION));
    // Failed before any handshake and never installed by this app: nothing is known.
    let ubuntu = entry(&entries, "Ubuntu-24.04");
    assert!(matches!(ubuntu.agent, Some(AgentStatusDto::Failed { .. })));
    assert_unknown_agent(ubuntu);
}

#[test]
fn a_disabled_distribution_keeps_the_version_this_app_installed_but_no_git() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    enable(&state, "Debian");
    disable_environment(&state, "Debian".into()).unwrap();

    let entries = list_environments(&state, false).unwrap();

    let debian = entry(&entries, "Debian");
    assert_eq!(debian.agent, Some(AgentStatusDto::NotEnabled));
    assert_eq!(debian.agent_version.as_deref(), Some(AGENT_VERSION));
    assert_eq!(debian.agent_update_available, Some(false));
    assert_eq!(debian.git, None, "no agent is running to say");
}

#[test]
fn an_agent_that_has_to_be_installed_again_has_no_known_version() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    enable(&state, "Debian");
    // The installed agent is gone: the next use of a client finds out.
    state.wsl.enable(
        "Debian",
        scripted_client(
            &fake,
            "Debian",
            "echo '<3>WSL (1 - Relay) ERROR: CreateProcessCommon:818: execvpe(/x) failed: No such file or directory' >&2\nexit 1\n",
        ),
    );
    let _ = open_repository(&state, r"\\wsl.localhost\Debian\home\u\repo".into());

    let entries = list_environments(&state, false).unwrap();

    let debian = entry(&entries, "Debian");
    assert_eq!(debian.agent, Some(AgentStatusDto::InstallNeeded));
    assert_unknown_agent(debian);

    // Nothing was installed again: disabling must not bring the old version
    // back. (The agent really is gone, which is what the probe then finds.)
    fs::remove_dir_all(fake.state().join("home/.local")).unwrap();
    disable_environment(&state, "Debian".into()).unwrap();
    let entries = rescan_environments(&state, false).unwrap();
    let debian = entry(&entries, "Debian");
    assert_eq!(debian.agent, Some(AgentStatusDto::NotEnabled));
    assert_unknown_agent(debian);
}

#[test]
fn a_tool_owned_distribution_names_its_owner_and_is_never_enabled() {
    let fake = Fake::new(LISTING);
    let state = fake.app();

    let entries = list_environments(&state, true).unwrap();
    let calls_after_listing = fake.calls();

    let docker = entry(&entries, "docker-desktop");
    assert!(docker.tool_owned);
    assert_eq!(docker.owner.as_deref(), Some("Docker Desktop"));
    for other in ["Windows", "Debian", "Ubuntu-24.04", "kali-linux"] {
        let other = entry(&entries, other);
        assert!(!other.tool_owned && other.owner.is_none(), "{}", other.name);
    }

    // Planning, confirming (with whatever token) and a different spelling are all refused.
    let mut refusals = Vec::new();
    for (name, confirmation) in [
        ("docker-desktop", None),
        (
            "Docker-Desktop",
            Some("0123456789abcdef0123456789abcdef".to_owned()),
        ),
        ("DOCKER-DESKTOP-DATA", None),
    ] {
        let error = enable_environment(&state, name.into(), confirmation).unwrap_err();
        assert_eq!(error.code, "tool_owned_distribution", "{name}");
        refusals.push(error.message);
    }
    assert!(refusals[0].contains("Docker Desktop"), "{}", refusals[0]);
    // Nothing more ran in any distribution (not even a listing was needed),
    // nothing was enabled.
    assert_eq!(fake.calls(), calls_after_listing);
    assert!(!fake.state().join("home/.local").exists());
    let entries = list_environments(&state, true).unwrap();
    assert!(!entry(&entries, "docker-desktop").enabled);
    assert_eq!(
        entry(&entries, "docker-desktop").agent,
        Some(AgentStatusDto::NotEnabled)
    );
}

#[test]
fn a_tool_owned_distribution_is_refused_even_when_it_is_not_listed_and_on_a_linux_host_it_is_wsl_unavailable(
) {
    let fake =
        Fake::new("  NAME      STATE           VERSION\r\n* Debian    Running         2\r\n");
    let state = fake.app();
    assert_code(
        enable_environment(&state, "rancher-desktop".into(), None),
        "tool_owned_distribution",
    );
    let linux = AppState::default().with_host(Host::Linux);
    assert_code(
        enable_environment(&linux, "docker-desktop".into(), None),
        "wsl_unavailable",
    );
}

#[test]
fn the_host_entry_counts_the_tool_owned_distributions_left_out() {
    let listing = "  NAME                  STATE           VERSION\r\n\
        * Debian                Running         2\r\n  \
        docker-desktop        Running         2\r\n  \
        docker-desktop-data   Stopped         2\r\n  \
        rancher-desktop       Stopped         2\r\n";
    let fake = Fake::new(listing);
    let state = fake.app();

    for entries in [
        list_environments(&state, false).unwrap(),
        rescan_environments(&state, false).unwrap(),
    ] {
        assert_eq!(names(&entries), ["Windows", "Debian"]);
        assert_eq!(entries[0].hidden_tool_owned, Some(3));
        assert!(entries[1..]
            .iter()
            .all(|entry| entry.hidden_tool_owned.is_none()));
    }
    for entries in [
        list_environments(&state, true).unwrap(),
        rescan_environments(&state, true).unwrap(),
    ] {
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0].hidden_tool_owned, Some(0));
    }
    // An enabled tool-owned distribution that is no longer detected is left out too.
    let state = with_client(&fake, "docker-desktop", "exit 0\n");
    fake.list("  NAME      STATE           VERSION\r\n* Debian    Running         2\r\n");
    assert_eq!(
        rescan_environments(&state, false).unwrap()[0].hidden_tool_owned,
        Some(1)
    );
    // A Linux host has no WSL to hide anything from.
    let linux = AppState::default().with_host(Host::Linux);
    assert_eq!(
        list_environments(&linux, false).unwrap()[0].hidden_tool_owned,
        Some(0)
    );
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
        assert_eq!(entries[0].wsl_problem, None);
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

/// T6a R4-006: a Windows whose WSL cannot be listed still lists Windows, and the
/// problem rides on the host entry, apart from the entries.
#[test]
fn a_failing_or_unreadable_listing_still_lists_windows_and_reports_the_problem_on_it() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    fs::write(fake.state().join("list-fails"), "").unwrap();
    // wsl.exe exists and answered with a failure: not "WSL is missing".
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(names(&entries), ["Windows"]);
    let problem = entries[0].wsl_problem.clone().unwrap();
    assert_eq!(problem.code, "wsl_list_failed");
    assert!(
        problem.message.contains("service is not running"),
        "{}",
        problem.message
    );
    assert_eq!(entries[0].hidden_tool_owned, Some(0));
    assert!(entries[0].enabled);

    fs::remove_file(fake.state().join("list-fails")).unwrap();
    fs::write(fake.state().join("list.bin"), [0xFF, 0xFE, 0x41]).unwrap();
    let entries = rescan_environments(&state, false).unwrap();
    assert_eq!(names(&entries), ["Windows"]);
    assert_eq!(
        entries[0].wsl_problem.clone().unwrap().code,
        "wsl_list_failed"
    );

    // The failure is not remembered: once WSL lists again, so does the next list.
    fake.list(LISTING);
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(
        names(&entries),
        ["Windows", "Debian", "Ubuntu-24.04", "kali-linux"]
    );
    assert!(entries.iter().all(|entry| entry.wsl_problem.is_none()));

    let missing = AppState::default()
        .with_host(Host::Windows)
        .with_wsl_program("/evolgit-no-such-wsl", Vec::<String>::new());
    for entries in [
        list_environments(&missing, false).unwrap(),
        rescan_environments(&missing, false).unwrap(),
    ] {
        assert_eq!(names(&entries), ["Windows"]);
        assert_eq!(
            entries[0].wsl_problem.clone().unwrap().code,
            "wsl_unavailable"
        );
    }
    // Enabling still says why, as an error.
    assert_code(
        enable_environment(&missing, "Debian".into(), None),
        "wsl_unavailable",
    );
}

#[test]
fn a_distribution_that_was_enabled_stays_listed_while_wsl_cannot_be_listed() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    enable(&state, "Debian");
    fs::write(fake.state().join("list-fails"), "").unwrap();

    let entries = rescan_environments(&state, false).unwrap();

    assert_eq!(names(&entries), ["Windows", "Debian"]);
    assert_eq!(
        entries[0].wsl_problem.clone().unwrap().code,
        "wsl_list_failed"
    );
    assert!(entry(&entries, "Debian").enabled);
    assert_eq!(entry(&entries, "Debian").wsl_problem, None);
    // It can still be turned off.
    disable_environment(&state, "Debian".into()).unwrap();
    let entries = rescan_environments(&state, false).unwrap();
    assert_eq!(names(&entries), ["Windows"]);
    assert_eq!(
        entries[0].wsl_problem.clone().unwrap().code,
        "wsl_list_failed"
    );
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
    // Stopped, nothing known about it, and checking would start it.
    assert_eq!(
        entry(&entries, "Ubuntu-24.04").agent,
        Some(AgentStatusDto::NotChecked)
    );

    let opened = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;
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
    let entries = rescan_environments(&state, false).unwrap();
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
    let via_agent = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;
    let elsewhere = open_repository(&state, unc("Ubuntu-24.04", &main))
        .unwrap()
        .repository;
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
    let old = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;

    let again = enable(&state, "Debian");

    assert_eq!(again.agent, Some(AgentStatusDto::Ready));
    assert_code(list_worktrees(&state, old.id), "unknown_repository");
    let fresh = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;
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
    let state = with_client(&fake, "docker-desktop", "exit 0\n");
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
    let state = with_client(&fake, "docker-desktop", "exit 0\n");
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
        assert_eq!(error.message, "Debian is already being enabled");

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
    fs::write(&bundle, old_agent(4)).unwrap();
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
fn an_installed_agent_of_the_previous_protocol_reports_reinstall() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let path = temp.0.join("old-agent.sh");
    // Protocol 4 is the one this slice retires: its agents need Reinstall agent.
    fs::write(&path, old_agent(4)).unwrap();
    let agents = WslAgents::default();
    agents.enable(
        "Debian",
        AgentClient::new(Launcher::new("/bin/sh", [&path]))
            .with_timeouts(Duration::from_secs(5), Duration::from_secs(5)),
    );
    let state = fake.app().with_wsl_agents(agents);
    // The first use is what finds out.
    let error = open_repository(&state, r"\\wsl.localhost\Debian\home\u\repo".into()).unwrap_err();
    assert_eq!(error.code, "protocol_mismatch");
    assert_eq!(
        error.message,
        "The EvolGit agent speaks protocol version 4; this app needs version 5"
    );

    let entries = list_environments(&state, false).unwrap();

    let debian = entry(&entries, "Debian");
    assert_eq!(
        debian.agent,
        Some(AgentStatusDto::Failed {
            code: error.code,
            message: error.message,
        })
    );
    assert!(debian.enabled);
    assert_unknown_agent(debian);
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
        "read -r line\n{reply} \"{id}\" '{{\"agentVersion\":\"0\",\"protocolVersion\":5}}'\n\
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
    let old = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;
    let new_client = AgentClient::new(Launcher::new(agent_binary(), ["--stdio"]));
    state.wsl.enable("Debian", new_client);
    let new = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;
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
        "wsl_list_failed",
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
    fs::write(fake.state().join("gate"), "Ubuntu-24.04").unwrap();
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

/// Asks `install_agent` for a plan.
fn install_plan(state: &AppState, name: &str, token: Option<String>) -> (String, bool) {
    match install_agent(state, name.into(), token).unwrap() {
        InstallAgentDto::Plan {
            confirmation,
            will_start,
            ..
        } => (confirmation, will_start),
        other => panic!("expected a plan, got {other:?}"),
    }
}

/// Plans, then confirms with the token the plan returned.
fn install(state: &AppState, name: &str) -> EnvironmentEntryDto {
    let (confirmation, _) = install_plan(state, name, None);
    match install_agent(state, name.into(), Some(confirmation)).unwrap() {
        InstallAgentDto::Installed { environment } => environment,
        other => panic!("expected the environment, got {other:?}"),
    }
}

/// What the probe is allowed to run in a distribution: nothing that writes.
const READ_ONLY: [&str; 5] = ["printenv", "test", "find", "sha256sum", "head"];

/// An agent of `version` as the installer leaves it: the file and its marker.
fn leave_installed(fake: &Fake, version: &str) {
    let dir = fake
        .state()
        .join(format!("home/.local/share/evolgit/agent/{version}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("evolgit-agent"), format!("agent {version}")).unwrap();
    let sha = AgentBundle::open(dir.join("evolgit-agent")).unwrap();
    fs::write(
        dir.join(".evolgit-installed"),
        format!("{}\n", sha.sha256()),
    )
    .unwrap();
}

#[test]
fn installing_without_confirmation_returns_the_plan_and_does_nothing() {
    let fake = Fake::new(LISTING);
    let state = fake.app();

    let stopped = install_agent(&state, "ubuntu-24.04".into(), None).unwrap();
    let running = install_agent(&state, "Debian".into(), None).unwrap();

    let InstallAgentDto::Plan {
        distro,
        will_start,
        agent_version,
        agent_path,
        confirmation,
    } = stopped
    else {
        panic!("expected a plan");
    };
    assert_eq!(distro, "Ubuntu-24.04");
    assert!(will_start);
    assert_eq!(agent_version, AGENT_VERSION);
    assert_eq!(
        agent_path,
        format!("~/.local/share/evolgit/agent/{AGENT_VERSION}/evolgit-agent")
    );
    assert_eq!(confirmation.len(), 32);
    assert!(matches!(
        running,
        InstallAgentDto::Plan {
            will_start: false,
            ..
        }
    ));
    assert!(fake.calls().is_empty());
    assert!(!fake.state().join("home/.local").exists());
}

#[test]
fn confirming_installs_the_agent_and_does_not_enable_the_distribution() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = fake.app();

    let installed = install(&state, "ubuntu-24.04");

    assert!(fake.installed_agent().is_file());
    assert!(fake
        .calls()
        .iter()
        .all(|call| call.starts_with("Ubuntu-24.04 ")));
    // Installed, and still not enabled: no client, no status other than "not enabled".
    assert_eq!(installed.name, "Ubuntu-24.04");
    assert!(!installed.enabled);
    assert_eq!(installed.agent, Some(AgentStatusDto::NotEnabled));
    assert_eq!(installed.agent_version.as_deref(), Some(AGENT_VERSION));
    assert_eq!(installed.agent_update_available, Some(false));
    assert_eq!(installed.git, None);
    // Installing started it.
    assert_eq!(installed.state, EnvironmentStateDto::Running);
    assert!(state.wsl.get("Ubuntu-24.04").is_none());
    let entries = list_environments(&state, false).unwrap();
    let ubuntu = entry(&entries, "Ubuntu-24.04");
    assert!(!ubuntu.enabled);
    assert_eq!(ubuntu.agent, Some(AgentStatusDto::NotEnabled));
    assert_eq!(ubuntu.agent_version.as_deref(), Some(AGENT_VERSION));
    assert_eq!(ubuntu.state, EnvironmentStateDto::Running);
    // Not routable: the path is still not the agent's.
    assert!(open_repository(&state, unc("Ubuntu-24.04", &main)).is_err());
    // Installing again is a no-op that still enables nothing.
    assert!(!install(&state, "Ubuntu-24.04").enabled);
    assert!(state.wsl.get("Ubuntu-24.04").is_none());
}

#[test]
fn a_same_version_rebuild_is_offered_while_enabled_and_reinstall_replaces_the_session() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    fs::copy(agent_binary(), fake.state().join("home/real-agent")).unwrap();
    let original = "#!/bin/sh\nexec \"$HOME/real-agent\" \"$@\"\n";
    let bundle = fake.state().join("bundle");
    fs::write(&bundle, original).unwrap();
    let state = fake.app_with_bundle(&bundle);
    let enabled = enable(&state, "Debian");
    assert_eq!(enabled.agent, Some(AgentStatusDto::Ready));
    let open = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;

    let rebuilt = format!("{original}# rebuilt agent\n");
    fs::write(&bundle, &rebuilt).unwrap();
    let before_scan = fake.calls().len();
    let scanned = rescan_environments(&state, false).unwrap();
    let debian = entry(&scanned, "Debian");
    assert!(debian.enabled);
    assert_eq!(debian.agent, Some(AgentStatusDto::Ready));
    assert_eq!(debian.git, enabled.git);
    assert_eq!(debian.agent_version.as_deref(), Some(AGENT_VERSION));
    assert_eq!(debian.agent_update_available, Some(true));

    let calls = fake.calls();
    assert!(calls[before_scan..]
        .iter()
        .any(|call| call == "Debian sha256sum"));
    for call in &calls[before_scan..] {
        let (distro, program) = call.split_once(' ').unwrap();
        assert_eq!(distro, "Debian");
        assert!(READ_ONLY.contains(&program), "{call}");
    }
    let cached = list_environments(&state, false).unwrap();
    assert_eq!(entry(&cached, "Debian").agent_update_available, Some(true));
    let (token, will_start) = install_plan(&state, "Debian", None);
    assert!(!will_start);
    assert_eq!(fake.calls(), calls);
    assert_eq!(
        fs::read_to_string(fake.installed_agent()).unwrap(),
        original
    );
    assert!(list_worktrees(&state, open.id.clone()).is_ok());

    let InstallAgentDto::Installed { environment } =
        install_agent(&state, "Debian".into(), Some(token)).unwrap()
    else {
        panic!("expected the confirmed reinstall to succeed");
    };
    assert!(environment.enabled);
    assert_eq!(environment.agent, Some(AgentStatusDto::Ready));
    assert_eq!(environment.agent_version.as_deref(), Some(AGENT_VERSION));
    assert_eq!(environment.agent_update_available, Some(false));
    assert_eq!(fs::read_to_string(fake.installed_agent()).unwrap(), rebuilt);
    assert_code(list_worktrees(&state, open.id), "unknown_repository");
    let fresh = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;
    assert!(list_worktrees(&state, fresh.id).is_ok());
}

#[test]
fn a_failed_reinstall_keeps_the_serving_session_and_can_be_retried_without_copying_again() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    fs::copy(agent_binary(), fake.state().join("home/real-agent")).unwrap();
    let original = "#!/bin/sh\nexec \"$HOME/real-agent\" \"$@\"\n";
    let bundle = fake.state().join("bundle");
    fs::write(&bundle, original).unwrap();
    let state = fake.app_with_bundle(&bundle);
    let enabled = enable(&state, "Debian");
    let open = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;

    let rebuilt = format!("{original}# rebuilt agent\n");
    fs::write(&bundle, &rebuilt).unwrap();
    let scanned = rescan_environments(&state, false).unwrap();
    assert_eq!(entry(&scanned, "Debian").agent_update_available, Some(true));
    // The staged installer's probe passes; only the launch at the installed path fails.
    fs::write(fake.state().join("fail-launch"), "").unwrap();
    let (token, _) = install_plan(&state, "Debian", None);
    let error = install_agent(&state, "Debian".into(), Some(token)).unwrap_err();

    assert_eq!(error.code, "agent_failed");
    assert_eq!(fs::read_to_string(fake.installed_agent()).unwrap(), rebuilt);
    assert!(list_worktrees(&state, open.id.clone()).is_ok());
    for entries in [
        list_environments(&state, false).unwrap(),
        rescan_environments(&state, false).unwrap(),
    ] {
        let debian = entry(&entries, "Debian");
        assert!(debian.enabled);
        assert_eq!(debian.agent, Some(AgentStatusDto::Ready));
        assert_eq!(debian.git, enabled.git);
        assert_eq!(debian.agent_version.as_deref(), Some(AGENT_VERSION));
        assert_eq!(debian.agent_update_available, Some(true));
    }
    assert_eq!(
        error.message,
        "The EvolGit agent did not start: the agent closed the connection (stderr: launch: it failed) (the agent that was already running stays in use)"
    );

    fs::remove_file(fake.state().join("fail-launch")).unwrap();
    let before_retry = fake.calls().len();
    let retried = install(&state, "Debian");
    assert!(retried.enabled);
    assert_eq!(retried.agent, Some(AgentStatusDto::Ready));
    assert_eq!(retried.agent_update_available, Some(false));
    assert_eq!(fs::read_to_string(fake.installed_agent()).unwrap(), rebuilt);
    assert!(!fake.calls()[before_retry..]
        .iter()
        .any(|call| call == "Debian dd"));
    assert_code(list_worktrees(&state, open.id), "unknown_repository");
    let fresh = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;
    assert!(list_worktrees(&state, fresh.id).is_ok());
    let scanned = rescan_environments(&state, false).unwrap();
    assert_eq!(
        entry(&scanned, "Debian").agent_update_available,
        Some(false)
    );
}

#[test]
fn installing_on_an_enabled_distribution_leaves_it_enabled_and_its_client_alone() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = fake.app();
    enable(&state, "Debian");
    let open = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;

    let scanned = rescan_environments(&state, false).unwrap();
    let debian = entry(&scanned, "Debian");
    assert!(debian.enabled);
    assert_eq!(debian.agent, Some(AgentStatusDto::Ready));
    assert_eq!(debian.agent_version.as_deref(), Some(AGENT_VERSION));
    assert_eq!(debian.agent_update_available, Some(false));

    let reinstalled = install(&state, "Debian");

    assert!(reinstalled.enabled);
    assert_eq!(reinstalled.agent, Some(AgentStatusDto::Ready));
    assert_eq!(reinstalled.agent_update_available, Some(false));
    assert!(list_worktrees(&state, open.id).is_ok());
}

/// An agent that is not there, as `wsl.exe --exec` reports it.
const MISSING_AGENT: &str = "echo '<3>WSL (1 - Relay) ERROR: CreateProcessCommon:818: execvpe(/x) failed: No such file or directory' >&2\nexit 1\n";

#[test]
fn installing_on_an_enabled_distribution_whose_agent_was_missing_leaves_it_ready() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = with_client(&fake, "Debian", MISSING_AGENT);
    let _ = open_repository(&state, unc("Debian", &main));
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(
        entry(&entries, "Debian").agent,
        Some(AgentStatusDto::InstallNeeded)
    );

    let installed = install(&state, "Debian");

    // Usable at once, with no second enabling: the same registration, restarted.
    assert!(installed.enabled);
    assert_eq!(installed.agent, Some(AgentStatusDto::Ready));
    assert_eq!(installed.agent_version.as_deref(), Some(AGENT_VERSION));
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(entry(&entries, "Debian").agent, Some(AgentStatusDto::Ready));
    assert_eq!(state.wsl.enabled(), ["Debian"]);
    let open = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;
    assert!(list_worktrees(&state, open.id).is_ok());
    // Other distributions are not enabled by it.
    assert!(state.wsl.get("Ubuntu-24.04").is_none());
}

#[test]
fn a_launch_that_fails_after_the_install_is_still_installed_and_shows_why() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = with_client(&fake, "Debian", MISSING_AGENT);
    let _ = open_repository(&state, unc("Debian", &main));
    fs::write(fake.state().join("fail-launch"), "").unwrap();

    let installed = install(&state, "Debian");

    // The install itself succeeded, and the distribution is still enabled...
    assert!(fake.installed_agent().is_file());
    assert!(installed.enabled);
    assert_eq!(state.wsl.enabled(), ["Debian"]);
    // ...but its agent does not start, and the status says why.
    for agent in [
        installed.agent,
        entry(&list_environments(&state, false).unwrap(), "Debian")
            .agent
            .clone(),
    ] {
        let Some(AgentStatusDto::Failed { code, message }) = agent else {
            panic!("{agent:?}");
        };
        assert_eq!(code, "agent_failed");
        assert!(message.contains("launch: it failed"), "{message}");
    }
    assert!(open_repository(&state, unc("Debian", &main)).is_err());
}

#[test]
fn a_disabling_during_an_install_does_not_bring_back_the_client_of_a_broken_agent() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = with_client(&fake, "Debian", MISSING_AGENT);
    let _ = open_repository(&state, unc("Debian", &main));
    let (token, _) = install_plan(&state, "Debian", None);
    fs::write(fake.state().join("gate"), "").unwrap();
    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let installing = scope.spawn(|| install_agent(&state, "Debian".into(), Some(token)));
        wait_for(&fake.state().join("reached"));
        disable_environment(&state, "Debian".into()).unwrap();
        fs::write(fake.state().join("release"), "").unwrap();
        assert!(installing.join().unwrap().is_ok());
    });
    assert!(fake.installed_agent().is_file());
    assert!(state.wsl.get("Debian").is_none());
    let entries = list_environments(&state, false).unwrap();
    assert!(!entry(&entries, "Debian").enabled);
    assert!(open_repository(&state, unc("Debian", &main)).is_err());
}

/// The stale-client check of `WslAgents::restart`, without the install: the
/// replacement was built for `old`, and by the time it arrives `old` is no
/// longer the distribution's client.
#[test]
fn a_replacement_built_for_a_client_that_was_disabled_or_replaced_registers_nothing() {
    let fake = Fake::new(LISTING);
    let ready = agent_saying(r#"{"agentVersion":"0.0.0","protocolVersion":5}"#);
    let agents = WslAgents::default();
    agents.enable("Debian", scripted_client(&fake, "broken", MISSING_AGENT));
    let old = agents.get("Debian").unwrap();

    // Disabled after the old client was captured: the replacement is refused.
    agents.disable("debian");
    agents.restart("Debian", &old, scripted_client(&fake, "late", &ready));
    assert!(agents.get("Debian").is_none());
    assert!(agents.enabled().is_empty());

    // Enabled again meanwhile: the newer client stays registered.
    agents.enable("Debian", scripted_client(&fake, "newer", &ready));
    let newer = agents.get("Debian").unwrap();
    agents.restart("DEBIAN", &old, scripted_client(&fake, "stale", &ready));
    assert!(Arc::ptr_eq(&agents.get("Debian").unwrap(), &newer));
    assert_eq!(agents.enabled(), ["Debian"]);

    // Control: a replacement for the client that is still registered is made.
    agents.restart("Debian", &newer, scripted_client(&fake, "fresh", &ready));
    let fresh = agents.get("Debian").unwrap();
    assert!(!Arc::ptr_eq(&fresh, &newer));
    assert_eq!(agents.enabled(), ["Debian"]);
}

#[test]
fn an_install_token_and_an_enable_token_do_not_work_for_each_other() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    let (install_token, _) = install_plan(&state, "Debian", None);

    // Not a token, a made-up one, the other command's: each is a plan again.
    let enable_token = match enable_environment(&state, "Debian".into(), None).unwrap() {
        EnableEnvironmentDto::Plan { confirmation, .. } => confirmation,
        other => panic!("expected a plan, got {other:?}"),
    };
    // Planning one replaced the other's pending token.
    let again = install_plan(&state, "Debian", Some(install_token.clone())).0;
    assert_ne!(again, install_token);
    for wrong in ["", "confirm-1", enable_token.as_str()] {
        install_plan(&state, "Debian", Some(wrong.into()));
    }
    let latest = install_plan(&state, "Debian", None).0;
    assert!(matches!(
        enable_environment(&state, "Debian".into(), Some(latest.clone())).unwrap(),
        EnableEnvironmentDto::Plan { .. }
    ));
    assert!(fake.calls().is_empty());
    assert!(!fake.installed_agent().exists());

    // The enable plan just issued is no use to install_agent either.
    let enable_token = match enable_environment(&state, "Debian".into(), None).unwrap() {
        EnableEnvironmentDto::Plan { confirmation, .. } => confirmation,
        other => panic!("expected a plan, got {other:?}"),
    };
    install_plan(&state, "Debian", Some(enable_token));
    assert!(fake.calls().is_empty());

    // The install plan's own token installs, once, and enables nothing.
    let (token, _) = install_plan(&state, "Debian", None);
    assert!(matches!(
        install_agent(&state, "Debian".into(), Some(token.clone())).unwrap(),
        InstallAgentDto::Installed { .. }
    ));
    assert!(fake.installed_agent().is_file());
    install_plan(&state, "Debian", Some(token));
    assert!(state.wsl.get("Debian").is_none());
}

#[test]
fn installing_refuses_a_tool_owned_distribution_by_name_and_a_linux_host() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    for (name, confirmation) in [
        ("docker-desktop", None),
        (
            "Docker-Desktop",
            Some("0123456789abcdef0123456789abcdef".to_owned()),
        ),
        ("rancher-desktop-data", None),
    ] {
        let error = install_agent(&state, name.into(), confirmation).unwrap_err();
        assert_eq!(error.code, "tool_owned_distribution", "{name}");
    }
    assert!(fake.calls().is_empty());
    let linux = AppState::default().with_host(Host::Linux);
    assert_code(
        install_agent(&linux, "docker-desktop".into(), None),
        "wsl_unavailable",
    );
    assert_code(
        install_agent(&linux, "Debian".into(), None),
        "wsl_unavailable",
    );
    assert_code(
        install_agent(&state, "NoSuchDistro".into(), None),
        "distro_not_found",
    );
}

#[test]
fn a_failed_install_installs_nothing_and_a_recoverable_error_keeps_the_token() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let not_an_agent = temp.0.join("evolgit-agent");
    fs::write(&not_an_agent, "#!/bin/sh\nexit 1\n").unwrap();
    let state = fake.app_with_bundle(&not_an_agent);
    let (token, _) = install_plan(&state, "Debian", None);
    assert_code(
        install_agent(&state, "Debian".into(), Some(token)),
        "agent_failed",
    );
    assert!(!fake.installed_agent().exists());
    assert!(state.wsl.get("Debian").is_none());

    // The listing fails before the install: the confirmation still works, once.
    let state = fake.app();
    let (token, _) = install_plan(&state, "Debian", None);
    fs::write(fake.state().join("list-fails"), "").unwrap();
    assert_code(
        install_agent(&state, "Debian".into(), Some(token.clone())),
        "wsl_list_failed",
    );
    fs::remove_file(fake.state().join("list-fails")).unwrap();
    assert!(matches!(
        install_agent(&state, "Debian".into(), Some(token.clone())).unwrap(),
        InstallAgentDto::Installed { .. }
    ));
    install_plan(&state, "Debian", Some(token));
}

#[test]
fn installing_runs_one_at_a_time_with_enabling_and_shows_the_agent_as_starting() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    list_environments(&state, false).unwrap();
    fs::write(fake.state().join("gate"), "").unwrap();
    let (token, _) = install_plan(&state, "Debian", None);

    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let installing = scope.spawn(|| install_agent(&state, "Debian".into(), Some(token)));
        wait_for(&fake.state().join("reached"));

        let entries = list_environments(&state, false).unwrap();
        assert_eq!(
            entry(&entries, "Debian").agent,
            Some(AgentStatusDto::Starting)
        );
        // Neither another install nor an enabling may start meanwhile.
        let (second, _) = install_plan(&state, "Debian", None);
        let error = install_agent(&state, "Debian".into(), Some(second)).unwrap_err();
        assert_eq!(error.code, "agent_failed");
        assert!(error.message.contains("already being"), "{}", error.message);
        let EnableEnvironmentDto::Plan { confirmation, .. } =
            enable_environment(&state, "Debian".into(), None).unwrap()
        else {
            panic!("expected a plan");
        };
        let error = enable_environment(&state, "Debian".into(), Some(confirmation)).unwrap_err();
        assert!(error.message.contains("already being"), "{}", error.message);

        fs::write(fake.state().join("release"), "").unwrap();
        assert!(matches!(
            installing.join().unwrap().unwrap(),
            InstallAgentDto::Installed { .. }
        ));
    });

    // Nothing was enabled by any of them.
    let entries = list_environments(&state, false).unwrap();
    assert!(!entry(&entries, "Debian").enabled);
    assert_eq!(
        entry(&entries, "Debian").agent,
        Some(AgentStatusDto::NotEnabled)
    );
    assert!(state.wsl.get("Debian").is_none());
}

#[test]
fn a_disabling_wins_over_an_install_that_has_not_started_and_kills_its_token() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    // Before the confirmation: its token is dead.
    let (token, _) = install_plan(&state, "Debian", None);
    disable_environment(&state, "Debian".into()).unwrap();
    install_plan(&state, "Debian", Some(token));

    // After it was consumed, while the call still lists: the call ends, nothing ran.
    let (token, _) = install_plan(&state, "Debian", None);
    fs::write(fake.state().join("gate-list"), "").unwrap();
    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let installing = scope.spawn(|| install_agent(&state, "Debian".into(), Some(token)));
        wait_for(&fake.state().join("reached"));
        disable_environment(&state, "Debian".into()).unwrap();
        fs::write(fake.state().join("release"), "").unwrap();
        let error = installing.join().unwrap().unwrap_err();
        assert!(error.message.contains("disabled"), "{}", error.message);
    });
    assert!(fake.calls().is_empty(), "something ran in the distribution");
    assert!(!fake.installed_agent().exists());
    assert!(state.wsl.get("Debian").is_none());
}

#[test]
fn a_disabling_during_an_install_cannot_enable_anything_and_the_agent_stays_installed() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    list_environments(&state, false).unwrap();
    fs::write(fake.state().join("gate"), "").unwrap();
    let (token, _) = install_plan(&state, "Debian", None);
    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let installing = scope.spawn(|| install_agent(&state, "Debian".into(), Some(token)));
        wait_for(&fake.state().join("reached"));
        disable_environment(&state, "debian".into()).unwrap();
        fs::write(fake.state().join("release"), "").unwrap();
        // The install had started: it ends, installed, and registers no client.
        assert!(installing.join().unwrap().is_ok());
    });
    assert!(fake.installed_agent().is_file());
    assert!(state.wsl.get("Debian").is_none());
    let entries = list_environments(&state, false).unwrap();
    assert!(!entry(&entries, "Debian").enabled);
    // A later enabling is a fresh one.
    fs::remove_file(fake.state().join("gate")).unwrap();
    assert!(enable(&state, "Debian").enabled);
}

#[test]
fn a_running_distribution_that_is_not_enabled_is_checked_read_only() {
    let fake = Fake::new(LISTING);
    leave_installed(&fake, "0.0.9");
    let home = fake.state().join("home");
    let state = fake.app();

    let entries = rescan_environments(&state, true).unwrap();

    let debian = entry(&entries, "Debian");
    assert_eq!(debian.agent, Some(AgentStatusDto::NotEnabled));
    assert!(!debian.enabled);
    assert_eq!(debian.agent_version.as_deref(), Some("0.0.9"));
    assert_eq!(debian.agent_update_available, Some(true));
    assert_eq!(debian.git, None);
    // Only the running, non-tool-owned, not enabled distribution was looked at,
    // and only by reading.
    let calls = fake.calls();
    assert!(!calls.is_empty());
    for call in &calls {
        let (distro, program) = call.split_once(' ').unwrap();
        assert_eq!(distro, "Debian", "{call}");
        assert!(READ_ONLY.contains(&program), "{call}");
    }
    assert!(!fs::read_dir(home.join(".local/share/evolgit/agent/0.0.9"))
        .unwrap()
        .any(|file| file.unwrap().file_name().to_string_lossy().contains("XXXX")));
    // Stopped: not checked, because checking would start it. Tool-owned: left alone.
    for name in ["Ubuntu-24.04", "kali-linux"] {
        let stopped = entry(&entries, name);
        assert_eq!(stopped.agent, Some(AgentStatusDto::NotChecked), "{name}");
        assert_unknown_agent(stopped);
    }
    assert_eq!(
        entry(&entries, "docker-desktop").agent,
        Some(AgentStatusDto::NotEnabled)
    );
}

#[test]
fn a_same_version_rebuild_is_detected_and_reinstalled_without_enabling_after_relaunch() {
    use std::io::Read;

    let fake = Fake::new(LISTING);
    let original = old_agent(evolgit_agent_client::PROTOCOL_VERSION as u32);
    let bundle = fake.state().join("bundle");
    fs::write(&bundle, &original).unwrap();
    let first = fake.app_with_bundle(&bundle);
    assert!(enable(&first, "Debian").enabled);
    drop(first);

    let rebuilt = format!("{original}# rebuilt agent\n");
    fs::write(&bundle, &rebuilt).unwrap();
    let state = fake.app_with_bundle(&bundle);
    let path = fake.installed_agent();
    let mut before_reinstall = fs::File::open(&path).unwrap();
    let before_list = fake.calls().len();
    let listed = list_environments(&state, false).unwrap();
    let debian = entry(&listed, "Debian");
    assert!(!debian.enabled);
    assert_eq!(debian.agent, Some(AgentStatusDto::NotChecked));
    assert_eq!(fake.calls().len(), before_list);

    let scanned = rescan_environments(&state, false).unwrap();
    let debian = entry(&scanned, "Debian");
    assert!(!debian.enabled);
    assert_eq!(debian.agent, Some(AgentStatusDto::NotEnabled));
    assert_eq!(debian.agent_version.as_deref(), Some(AGENT_VERSION));
    assert_eq!(debian.agent_update_available, Some(true));
    assert_eq!(debian.git, None);
    let calls = fake.calls();
    assert!(calls.len() > before_list);
    for call in &calls[before_list..] {
        let (distro, program) = call.split_once(' ').unwrap();
        assert_eq!(distro, "Debian");
        assert!(READ_ONLY.contains(&program), "{call}");
    }

    let (token, will_start) = install_plan(&state, "Debian", None);
    assert!(!will_start);
    assert_eq!(fake.calls(), calls);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let InstallAgentDto::Installed { environment } =
        install_agent(&state, "Debian".into(), Some(token)).unwrap()
    else {
        panic!("expected the confirmed reinstall to succeed");
    };
    assert!(!environment.enabled);
    assert_eq!(environment.agent, Some(AgentStatusDto::NotEnabled));
    assert_eq!(environment.agent_version.as_deref(), Some(AGENT_VERSION));
    assert_eq!(environment.agent_update_available, Some(false));
    assert_eq!(fs::read_to_string(&path).unwrap(), rebuilt);
    let mut old_bytes = String::new();
    before_reinstall.read_to_string(&mut old_bytes).unwrap();
    assert_eq!(
        old_bytes, original,
        "the old file must not be overwritten in place"
    );

    let rescanned = rescan_environments(&fake.app_with_bundle(&bundle), false).unwrap();
    assert_eq!(
        entry(&rescanned, "Debian").agent_update_available,
        Some(false)
    );
}

#[test]
fn nothing_installed_in_a_running_distribution_is_not_installed_not_unchecked() {
    let fake = Fake::new(LISTING);
    let state = fake.app();

    let entries = rescan_environments(&state, false).unwrap();

    let debian = entry(&entries, "Debian");
    assert_eq!(debian.agent, Some(AgentStatusDto::NotEnabled));
    assert_unknown_agent(debian);
    // Looking never creates anything.
    assert!(!fake.state().join("home/.local").exists());
}

#[test]
fn the_check_happens_on_rescan_and_the_list_reuses_it_until_the_next_one() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    // A list never looks, cached detection or not: only a rescan does.
    list_environments(&state, false).unwrap();
    assert!(fake.calls().is_empty());
    rescan_environments(&state, false).unwrap();
    assert!(!fake.calls().is_empty());

    // Another app installs the current agent; this list still reuses its scan.
    install(&fake.app(), "Debian");
    let after_install = fake.calls().len();
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(fake.calls().len(), after_install);
    assert_unknown_agent(entry(&entries, "Debian"));

    // A rescan looks again and sees what is there now.
    let entries = rescan_environments(&state, false).unwrap();
    assert!(fake.calls().len() > after_install);
    let debian = entry(&entries, "Debian");
    assert_eq!(debian.agent_version.as_deref(), Some(AGENT_VERSION));
    assert_eq!(debian.agent_update_available, Some(false));
    // The list now answers from that rescan.
    let before = fake.calls().len();
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(fake.calls().len(), before);
    assert_eq!(
        entry(&entries, "Debian").agent_version.as_deref(),
        Some(AGENT_VERSION)
    );
}

#[test]
fn a_distribution_that_started_running_is_checked_by_the_next_rescan() {
    let fake = Fake::new(LISTING);
    leave_installed(&fake, "0.0.9");
    let state = fake.app();
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(
        entry(&entries, "Ubuntu-24.04").agent,
        Some(AgentStatusDto::NotChecked)
    );

    fake.list(&LISTING.replacen("Stopped", "Running", 1));
    let entries = rescan_environments(&state, false).unwrap();

    let ubuntu = entry(&entries, "Ubuntu-24.04");
    assert_eq!(ubuntu.agent, Some(AgentStatusDto::NotEnabled));
    assert_eq!(ubuntu.agent_version.as_deref(), Some("0.0.9"));
}

#[test]
fn a_check_that_fails_is_not_checked_and_does_not_fail_the_listing() {
    let fake = Fake::new(LISTING);
    fs::write(fake.state().join("probe-fails"), "").unwrap();
    let state = fake.app();

    let entries = rescan_environments(&state, false).unwrap();

    let debian = entry(&entries, "Debian");
    assert_eq!(debian.agent, Some(AgentStatusDto::NotChecked));
    assert_unknown_agent(debian);
    assert_eq!(entries.len(), 4);
}

#[test]
fn a_command_of_the_check_that_fails_is_not_checked_not_not_installed() {
    // `test` cannot say that nothing is there, nor can `sha256sum` or `head` say
    // that what is there is not ours.
    for (program, installed) in [("test", false), ("sha256sum", true), ("head", true)] {
        let fake = Fake::new(LISTING);
        if installed {
            leave_installed(&fake, "0.0.9");
        }
        fs::write(fake.state().join(format!("fail-{program}")), "").unwrap();
        let state = fake.app();

        let entries = rescan_environments(&state, false).unwrap();

        let debian = entry(&entries, "Debian");
        assert_eq!(debian.agent, Some(AgentStatusDto::NotChecked), "{program}");
        assert_unknown_agent(debian);
    }
}

#[test]
fn what_this_app_installed_is_known_and_not_looked_for_again() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    install(&state, "Debian");
    let calls = fake.calls().len();

    let entries = list_environments(&state, false).unwrap();
    let entries_after_rescan = rescan_environments(&state, false).unwrap();

    for entries in [entries, entries_after_rescan] {
        let debian = entry(&entries, "Debian");
        assert_eq!(debian.agent, Some(AgentStatusDto::NotEnabled));
        assert_eq!(debian.agent_version.as_deref(), Some(AGENT_VERSION));
    }
    assert_eq!(fake.calls().len(), calls, "Debian was checked again");
}

#[test]
fn a_linux_host_checks_nothing() {
    let fake = Fake::new(LISTING);
    let state = fake.app().with_host(Host::Linux);
    assert_eq!(list_environments(&state, true).unwrap().len(), 1);
    assert_eq!(rescan_environments(&state, true).unwrap().len(), 1);
    assert!(fake.calls().is_empty());
}

#[test]
fn a_cached_running_state_is_never_probed_after_the_distribution_stopped() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    // An unconfirmed plan caches Debian as Running without probing it.
    plan(&state, None);
    // Then the user stops it: the cache does not know.
    fake.list(&LISTING.replacen("Running", "Stopped", 1));

    let entries = list_environments(&state, false).unwrap();

    assert!(fake.calls().is_empty(), "listing ran {:?}", fake.calls());
    assert_eq!(
        entry(&entries, "Debian").agent,
        Some(AgentStatusDto::NotChecked)
    );
}

#[test]
fn a_list_runs_nothing_in_any_distribution_and_reports_not_checked() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    list_environments(&state, false).unwrap();
    let entries = list_environments(&state, true).unwrap();
    assert!(fake.calls().is_empty(), "listing ran {:?}", fake.calls());
    for name in ["Debian", "Ubuntu-24.04", "kali-linux"] {
        assert_eq!(
            entry(&entries, name).agent,
            Some(AgentStatusDto::NotChecked)
        );
    }
}

#[test]
fn the_first_list_runs_nothing_the_rescan_checks_and_a_plan_for_another_keeps_the_result() {
    let fake = Fake::new(LISTING);
    leave_installed(&fake, "0.0.9");
    let state = fake.app();

    // Nothing is known, and a list does not look: not checked, nothing ran.
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(
        entry(&entries, "Debian").agent,
        Some(AgentStatusDto::NotChecked)
    );
    assert!(fake.calls().is_empty(), "listing ran {:?}", fake.calls());

    let entries = rescan_environments(&state, false).unwrap();
    let debian = entry(&entries, "Debian");
    assert_eq!(debian.agent_version.as_deref(), Some("0.0.9"));
    assert_eq!(debian.agent_update_available, Some(true));
    assert_eq!(
        entry(&entries, "Ubuntu-24.04").agent,
        Some(AgentStatusDto::NotChecked)
    );
    let calls = fake.calls().len();

    // Asking for the plan of another distribution detects again but does not
    // forget what was found, and the list reuses it without looking.
    install_plan(&state, "Ubuntu-24.04", None);
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(
        entry(&entries, "Debian").agent_version.as_deref(),
        Some("0.0.9")
    );
    assert_eq!(fake.calls().len(), calls);
}

#[test]
fn a_probe_that_finishes_after_a_newer_detection_says_the_distribution_stopped_is_discarded() {
    let fake = Fake::new(LISTING);
    leave_installed(&fake, "0.0.9");
    let state = fake.app();
    fs::write(fake.state().join("gate"), "").unwrap();

    let entries = thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let scanning = scope.spawn(|| rescan_environments(&state, false));
        // The probe is in flight (its own listing said Running); then the user
        // stops Debian and a plan's detection records it.
        wait_for(&fake.state().join("reached"));
        fake.list(&LISTING.replacen("Running", "Stopped", 1));
        plan(&state, None);
        fs::write(fake.state().join("release"), "").unwrap();
        scanning.join().unwrap().unwrap()
    });

    for entries in [entries, list_environments(&state, false).unwrap()] {
        let debian = entry(&entries, "Debian");
        assert_eq!(debian.state, EnvironmentStateDto::Stopped);
        assert_eq!(debian.agent, Some(AgentStatusDto::NotChecked));
        assert_unknown_agent(debian);
    }
}

#[test]
fn a_scan_asks_again_before_each_probe_and_never_probes_a_distribution_that_stopped() {
    let listing = "  NAME      STATE           VERSION\r\n\
        * Debian    Running         2\r\n  \
        Alpine    Running         2\r\n";
    let fake = Fake::new(listing);
    leave_installed(&fake, "0.0.9");
    let state = fake.app();
    fs::write(fake.state().join("gate"), "").unwrap();

    let entries = thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let scanning = scope.spawn(|| rescan_environments(&state, false));
        // The first probe is held; meanwhile Alpine stops.
        wait_for(&fake.state().join("reached"));
        fake.list(&listing.replacen("Alpine    Running", "Alpine    Stopped", 1));
        fs::write(fake.state().join("release"), "").unwrap();
        scanning.join().unwrap().unwrap()
    });

    // The scan began with Alpine Running, but a newer detection says it stopped.
    assert!(
        fake.calls().iter().all(|call| call.starts_with("Debian ")),
        "{:?}",
        fake.calls()
    );
    assert_eq!(
        entry(&entries, "Debian").agent_version.as_deref(),
        Some("0.0.9")
    );
    let alpine = entry(&entries, "Alpine");
    assert_eq!(alpine.agent, Some(AgentStatusDto::NotChecked));
    assert_eq!(alpine.state, EnvironmentStateDto::Stopped);
}

/// T6e first review R4-003: the whole rescan has a time budget. Debian's probe
/// hangs (the gate holds its `printenv`); once the budget is spent the rescan
/// returns, Alpine, which was still to be looked at, is never touched, and both
/// read "not checked". The release guard is inside the scope, so a failing
/// assertion cannot leave the probe waiting; the wait for the answer is bounded.
#[test]
fn a_rescan_has_a_total_time_budget_and_reports_the_rest_not_checked() {
    let listing = "  NAME      STATE           VERSION\r\n\
        * Debian    Running         2\r\n  \
        Alpine    Running         2\r\n";
    let fake = Fake::new(listing);
    leave_installed(&fake, "0.0.9");
    let state = fake.app().with_scan_budget(Duration::from_millis(400));
    fs::write(fake.state().join("gate"), "").unwrap();

    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let (done, answer) = std::sync::mpsc::channel();
        scope.spawn(|| {
            let done = done;
            let _ = done.send(rescan_environments(&state, false));
        });
        let started = std::time::Instant::now();
        let entries = answer
            .recv_timeout(Duration::from_secs(5))
            .expect("the rescan outlived its budget")
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));

        for name in ["Debian", "Alpine"] {
            let found = entry(&entries, name);
            assert_eq!(found.agent, Some(AgentStatusDto::NotChecked), "{name}");
            assert_unknown_agent(found);
        }
        assert!(
            fake.calls().iter().all(|call| call.starts_with("Debian ")),
            "{:?}",
            fake.calls()
        );

        // The probe that was already running ends by its own deadline, and
        // whatever it finds later does not reach the list.
        fs::write(fake.state().join("release"), "").unwrap();
        let entries = list_environments(&state, false).unwrap();
        assert_eq!(
            entry(&entries, "Debian").agent,
            Some(AgentStatusDto::NotChecked)
        );
    });
}

#[test]
fn a_rescan_with_no_time_left_lists_and_looks_at_nothing() {
    let fake = Fake::new(LISTING);
    leave_installed(&fake, "0.0.9");
    let state = fake.app().with_scan_budget(Duration::ZERO);

    // Not even the listing fits: the degraded answer, as for a failed listing.
    let entries = rescan_environments(&state, false).unwrap();

    assert_eq!(names(&entries), ["Windows"]);
    assert_eq!(
        entries[0].wsl_problem.clone().unwrap().code,
        "wsl_list_failed"
    );
    assert!(fake.calls().is_empty(), "{:?}", fake.calls());
}

/// R3-001 / R4-001: the budget starts when the rescan does, so a slow initial
/// listing (held by the gate) cannot outlast it: the rescan answers with the
/// degraded result within the budget and never starts a probe.
#[test]
fn a_slow_initial_listing_counts_against_the_scan_budget_and_no_probe_starts() {
    let fake = Fake::new(LISTING);
    leave_installed(&fake, "0.0.9");
    let state = fake.app().with_scan_budget(Duration::from_millis(400));
    fs::write(fake.state().join("gate-list"), "").unwrap();

    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let (done, answer) = std::sync::mpsc::channel();
        scope.spawn(|| {
            let done = done;
            let _ = done.send(rescan_environments(&state, false));
        });
        let started = std::time::Instant::now();
        let entries = answer
            .recv_timeout(Duration::from_secs(5))
            .expect("the rescan outlived its budget in the listing")
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));

        assert_eq!(names(&entries), ["Windows"]);
        assert_eq!(
            entries[0].wsl_problem.clone().unwrap().code,
            "wsl_list_failed"
        );
        assert!(fake.calls().is_empty(), "{:?}", fake.calls());
    });
}

/// T6a R4-004: enabling again keeps the client that works until the replacement
/// has passed its handshake. Here the replacement cannot start (the launch
/// fails), so the previous client, its agent and its open repositories stay,
/// and the call says why it did not replace them.
#[test]
fn enabling_again_keeps_the_working_client_when_the_replacement_fails_its_handshake() {
    let fake = Fake::new(LISTING);
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = fake.app();
    enable(&state, "Debian");
    let old = state.wsl.get("Debian").unwrap();
    let open = open_repository(&state, unc("Debian", &main))
        .unwrap()
        .repository;
    // The installer's own probe of the agent passes; the new client's launch fails.
    fs::write(fake.state().join("fail-launch-after"), "1").unwrap();

    let EnableEnvironmentDto::Plan { confirmation, .. } =
        enable_environment(&state, "Debian".into(), None).unwrap()
    else {
        panic!("expected a plan");
    };
    let error = enable_environment(&state, "Debian".into(), Some(confirmation)).unwrap_err();

    assert_eq!(error.code, "agent_failed");
    assert!(
        error.message.contains("launch: it failed"),
        "{}",
        error.message
    );
    // Still the same client, ready, and the repository opened through it works.
    assert!(Arc::ptr_eq(&state.wsl.get("Debian").unwrap(), &old));
    let entries = list_environments(&state, false).unwrap();
    assert!(entry(&entries, "Debian").enabled);
    assert_eq!(entry(&entries, "Debian").agent, Some(AgentStatusDto::Ready));
    assert!(list_worktrees(&state, open.id).is_ok());

    // Once the replacement does start, it replaces the old one as before.
    fs::remove_file(fake.state().join("fail-launch-after")).unwrap();
    assert_eq!(enable(&state, "Debian").agent, Some(AgentStatusDto::Ready));
    assert!(!Arc::ptr_eq(&state.wsl.get("Debian").unwrap(), &old));
}

/// T6a R4-004, for `install_agent`'s restart: the client it set out to replace
/// recovers while the replacement is still starting (held at its handshake);
/// a client that works is not replaced.
#[test]
fn a_restart_does_not_replace_a_client_that_recovered_while_the_replacement_started() {
    let fake = Fake::new(LISTING);
    let ready = agent_saying(r#"{"agentVersion":"0.0.0","protocolVersion":5}"#);
    let script = fake.temp.0.join("Debian-agent.sh");
    fs::write(&script, MISSING_AGENT).unwrap();
    let agents = WslAgents::default();
    agents.enable(
        "Debian",
        AgentClient::new(Launcher::new("/bin/sh", [script.clone()]))
            .with_timeouts(Duration::from_secs(5), Duration::from_secs(5))
            .with_backoff(Duration::from_millis(1), Duration::from_millis(1)),
    );
    let state = fake.app().with_wsl_agents(agents);
    let old = state.wsl.get("Debian").unwrap();
    let (token, _) = install_plan(&state, "Debian", None);
    fs::write(fake.state().join("gate-launch"), "").unwrap();

    thread::scope(|scope| {
        let _release = Release(fake.state().join("release-launch"));
        let installing = scope.spawn(|| install_agent(&state, "Debian".into(), Some(token)));
        // The replacement is starting; meanwhile the old agent comes back.
        wait_for(&fake.state().join("reached-launch"));
        fs::write(&script, &ready).unwrap();
        old.ensure_started().unwrap();
        fs::write(fake.state().join("release-launch"), "").unwrap();
        assert!(installing.join().unwrap().is_ok());
    });

    assert!(Arc::ptr_eq(&state.wsl.get("Debian").unwrap(), &old));
    assert_eq!(old.state(), evolgit_agent_client::AgentState::Ready);
}

/// Whether anything listed the agents directory to prune it: nothing else of an
/// enabling or install lists it (and no rescan runs here).
fn pruned(fake: &Fake) -> bool {
    fs::read_to_string(fake.state().join("args.log"))
        .unwrap_or_default()
        .lines()
        .any(|line| {
            line.starts_with("find ")
                && line.contains("/evolgit/agent -mindepth 1 -maxdepth 1 -type d -print0")
        })
}

/// D10: the app never prunes on its own, whatever it enabled or installed: an
/// agent another app instance may still relaunch must stay. Nothing lists the
/// agents directory, and an old owned version is still there afterwards. (The
/// bundled version is 0.0.0, so no directory can be older than it; what a prune
/// would keep or remove is the installer's own tests.)
#[test]
fn enabling_and_installing_never_prune_old_versions() {
    let fake = Fake::new(LISTING);
    leave_installed(&fake, "0.0.1");
    let old = fake.state().join("home/.local/share/evolgit/agent/0.0.1");
    let state = fake.app();
    list_environments(&state, false).unwrap();
    let (token, _) = install_plan(&state, "Debian", None);

    install_agent(&state, "Debian".into(), Some(token)).unwrap();
    assert!(enable(&state, "Debian").enabled);

    assert!(fake.installed_agent().is_file());
    assert!(!pruned(&fake));
    assert!(old.join("evolgit-agent").is_file() && old.join(".evolgit-installed").is_file());
}

/// T10 R3-001 / R4-001, remaining gap: time that passes after the rescan began
/// and before its first command counts against the budget. The delay stands for
/// it; the listing (held by the gate) gets what is left, not the whole budget.
#[test]
fn the_initial_listing_of_a_rescan_gets_only_the_time_the_budget_has_left() {
    let fake = Fake::new(LISTING);
    let state = fake
        .app()
        .with_scan_budget(Duration::from_millis(1000))
        .with_scan_entry_delay(Duration::from_millis(700));
    fs::write(fake.state().join("gate-list"), "").unwrap();

    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let (done, answer) = std::sync::mpsc::channel();
        scope.spawn(|| {
            let done = done;
            let _ = done.send(rescan_environments(&state, false));
        });
        let started = std::time::Instant::now();
        let entries = answer
            .recv_timeout(Duration::from_secs(10))
            .expect("the rescan outlived its budget")
            .unwrap();

        // 700 ms + the 300 ms left; with the whole budget it would be 1.7 s.
        assert!(
            started.elapsed() < Duration::from_millis(1400),
            "{:?}",
            started.elapsed()
        );
        assert!(fake.state().join("reached").exists());
        assert_eq!(names(&entries), ["Windows"]);
        assert_eq!(
            entries[0].wsl_problem.clone().unwrap().code,
            "wsl_list_failed"
        );
    });
}

#[test]
fn a_rescan_whose_budget_ran_out_before_its_listing_does_not_list() {
    let fake = Fake::new(LISTING);
    let state = fake
        .app()
        .with_scan_budget(Duration::from_millis(300))
        .with_scan_entry_delay(Duration::from_millis(500));
    fs::write(fake.state().join("gate-list"), "").unwrap();

    thread::scope(|scope| {
        let _release = Release(fake.state().join("release"));
        let (done, answer) = std::sync::mpsc::channel();
        scope.spawn(|| {
            let done = done;
            let _ = done.send(rescan_environments(&state, false));
        });
        let entries = answer
            .recv_timeout(Duration::from_secs(10))
            .expect("the rescan did not answer")
            .unwrap();

        assert_eq!(names(&entries), ["Windows"]);
        assert_eq!(
            entries[0].wsl_problem.clone().unwrap().code,
            "wsl_list_failed"
        );
        // The listing was never started, not even to be killed.
        assert!(!fake.state().join("reached").exists());
    });
}

/// T10 R4-002 / R3-002: a rescan that fails after a successful one drops the
/// cached detection, so the next list looks again and reports the problem
/// instead of showing stale distributions without the warning.
#[test]
fn a_failed_rescan_invalidates_the_cached_detection() {
    let fake = Fake::new(LISTING);
    let state = fake.app();
    let entries = rescan_environments(&state, false).unwrap();
    assert_eq!(
        names(&entries),
        ["Windows", "Debian", "Ubuntu-24.04", "kali-linux"]
    );
    fs::write(fake.state().join("list-fails"), "").unwrap();

    let entries = rescan_environments(&state, false).unwrap();
    assert_eq!(names(&entries), ["Windows"]);

    // Still failing: the list retries and says so, it does not show the old ones.
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(names(&entries), ["Windows"]);
    assert_eq!(
        entries[0].wsl_problem.clone().unwrap().code,
        "wsl_list_failed"
    );
    // Working again: the same list finds them.
    fs::remove_file(fake.state().join("list-fails")).unwrap();
    let entries = list_environments(&state, false).unwrap();
    assert_eq!(
        names(&entries),
        ["Windows", "Debian", "Ubuntu-24.04", "kali-linux"]
    );
    assert!(entries[0].wsl_problem.is_none());
}

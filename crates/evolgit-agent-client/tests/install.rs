//! The installer against a fake `wsl`: a `/bin/sh` script that checks the
//! `--distribution <name> --exec <command...>` shape, logs what it was asked to
//! run, and then `exec`s the real command (`mkdir`, `dd`, `sha256sum`...) with
//! `HOME` pointing into a temporary directory. Failures (a corrupted or
//! interrupted copy, an unknown distribution) are switched on by files in the
//! fake's state directory.
//!
//! This is NOT WSL proof: no `wsl.exe`, no distribution, no Windows pipes.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod support;

use std::{
    env, fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

use evolgit_agent_client::{
    AgentBundle, AgentClient, AgentState, Installed, Installer, Launcher, AGENT_VERSION,
};
use serde_json::Value;

use support::{Fixture, TempDir};

/// What a finished install leaves in the version directory.
const MARKED: [&str; 2] = [".evolgit-installed", "evolgit-agent"];

fn code<T: std::fmt::Debug>(result: Result<T, evolgit_wire::error::IpcError>) -> String {
    result.unwrap_err().code
}

#[test]
fn installs_under_the_resolved_home_and_returns_the_absolute_path() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);

    let installed = fixture
        .installer("Debian", "0.1.0")
        .install(&bundle)
        .unwrap();

    let expected = format!(
        "{}/.local/share/evolgit/agent/0.1.0/evolgit-agent",
        fixture.home().display()
    );
    assert_eq!(installed.path, expected);
    assert_eq!(installed.version, "0.1.0");
    assert!(installed.copied);
    assert!(installed.marker_written);
    let target = Path::new(&installed.path);
    assert_eq!(fs::read(target).unwrap(), fs::read(bundle.path()).unwrap());
    assert_eq!(fs::metadata(target).unwrap().mode() & 0o777, 0o755);
    // Only the final file: no temporary file is left next to it.
    assert_eq!(Fixture::entries(target.parent().unwrap()), MARKED);
}

#[test]
fn every_command_goes_through_exec_with_no_shell_and_the_copy_is_verified_before_the_rename() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    fixture
        .installer("Debian", "0.1.0")
        .install(&bundle)
        .unwrap();

    // `--exec` does not expand `~`, so the home is asked for first.
    let calls: Vec<_> = fixture
        .calls()
        .into_iter()
        .map(|call| {
            if call.starts_with('/') {
                "<agent>".into()
            } else {
                call
            }
        })
        .collect();
    assert_eq!(
        calls,
        [
            "printenv",
            "realpath", // the home...
            "test",     // ...then the deepest part of the version directory that exists:
            "test",     // none of the five does yet
            "test",
            "test",
            "test",
            "mkdir",
            "realpath", // the same, as a guard against a race
            "test",
            "realpath",
            "find",      // orphaned temporary files of this directory
            "sha256sum", // is it installed already?
            "mktemp",
            "dd",
            "sha256sum", // the copy, before it can reach the final path
            "chmod",
            "sync",    // the data is on disk before the rename can make it the agent
            "<agent>", // the handshake with the staged file, before it is promoted
            "mv",
            "find", // is there a marker, as a regular file? (none yet: nothing is read)
            "mktemp",
            "dd",
            "mv", // and no other `find`: install never looks at other versions
        ]
    );
}

#[test]
fn a_distribution_name_with_spaces_and_shell_metacharacters_is_a_single_argument() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let name = "De bian; $(touch pwned) `touch pwned` 'q' \"d\" && echo x | cat > pwned";
    let installer = fixture.installer(name, "0.1.0");

    let installed = installer.install(&bundle).unwrap();

    let distros = fixture.log("distros.log");
    assert!(distros.len() >= 8);
    assert!(distros.iter().all(|logged| logged == name), "{distros:?}");
    assert!(!Path::new("pwned").exists());
    assert!(!fixture.state().join("pwned").exists());
    let launcher = installer.launcher(&installed);
    let args: Vec<_> = launcher
        .args()
        .iter()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(args[2..4], ["--distribution", name]);
}

#[test]
fn a_checksum_mismatch_leaves_no_installed_binary() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    fixture.switch("corrupt");

    let error = fixture
        .installer("Debian", "0.1.0")
        .install(&bundle)
        .unwrap_err();

    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("checksum"), "{}", error.message);
    // The directory exists (mkdir), but nothing is in it: no final binary and
    // no temporary file.
    assert_eq!(
        Fixture::entries(&fixture.agents().join("0.1.0")),
        [] as [&str; 0]
    );
    assert!(!fixture.calls().contains(&"mv".to_owned()));
}

#[test]
fn an_interrupted_copy_leaves_no_partial_binary_at_the_final_path() {
    let fixture = Fixture::new();
    // Big enough to still be writing when the fake `wsl` goes away.
    let first = fixture.bundle("agent-a", 4, "a", 300_000);
    fixture.switch("interrupt");

    let error = fixture
        .installer("Debian", "0.1.0")
        .install(&first)
        .unwrap_err();
    assert_eq!(error.code, "agent_failed");
    let version_dir = fixture.agents().join("0.1.0");
    assert_eq!(Fixture::entries(&version_dir), [] as [&str; 0]);

    // An agent already installed survives an interrupted upgrade of the same version.
    fixture.switch_off("interrupt");
    let installed = fixture
        .installer("Debian", "0.1.0")
        .install(&first)
        .unwrap();
    let second = fixture.bundle("agent-b", 4, "b", 300_000);
    fixture.switch("interrupt");
    assert!(fixture
        .installer("Debian", "0.1.0")
        .install(&second)
        .is_err());
    assert_eq!(
        fs::read(&installed.path).unwrap(),
        fs::read(first.path()).unwrap()
    );
    assert_eq!(Fixture::entries(&version_dir), MARKED);
}

#[test]
fn a_second_run_with_the_same_version_and_checksum_changes_nothing() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let installer = fixture.installer("Debian", "0.1.0");
    let first = installer.install(&bundle).unwrap();
    assert!(first.copied);
    let before = fs::metadata(&first.path).unwrap();
    fixture.forget_calls();

    let second = installer.install(&bundle).unwrap();

    assert!(!second.copied);
    assert_eq!(second.path, first.path);
    let after = fs::metadata(&first.path).unwrap();
    assert_eq!(
        (before.ino(), before.mtime_nsec()),
        (after.ino(), after.mtime_nsec())
    );
    let calls = fixture.calls();
    for write in ["mktemp", "dd", "chmod", "mv", "rm"] {
        assert!(!calls.contains(&write.to_owned()), "{write} in {calls:?}");
    }
}

#[test]
fn a_corrupted_installed_agent_is_replaced_by_the_next_run() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let installer = fixture.installer("Debian", "0.1.0");
    let first = installer.install(&bundle).unwrap();
    fs::write(&first.path, "").unwrap();

    let again = installer.install(&bundle).unwrap();

    assert!(again.copied);
    assert_eq!(
        fs::read(&again.path).unwrap(),
        fs::read(bundle.path()).unwrap()
    );
}

#[test]
fn cleanup_keeps_the_new_and_the_running_version_and_removes_the_older_ones() {
    let fixture = Fixture::new();
    for name in [
        "0.1.0",
        "0.0.1",
        "0.0.2",
        "0.0.10",
        "0.5.0",
        "not a version",
        "1.0.0-rc1",
    ] {
        old_version(&fixture, name);
    }

    let removed = fixture
        .installer("Debian", "0.1.0")
        .prune(Some("0.0.2"))
        .unwrap();

    assert_eq!(removed, ["0.0.1", "0.0.10"]);
    // The running 0.0.2, the new 0.3.0, a newer 0.5.0 and the names that are not
    // plain versions stay.
    assert_eq!(
        Fixture::entries(&fixture.agents()),
        ["0.0.2", "0.1.0", "0.5.0", "1.0.0-rc1", "not a version"]
    );
}

#[test]
fn cleanup_ignores_names_with_newlines_and_things_that_are_not_directories() {
    let fixture = Fixture::new();
    let agents = fixture.agents();
    // Split on newlines, this name would look like the two versions 0.0.1 and
    // 0.0.2, neither of which exists.
    let tricky = "0.0.1\n0.0.2";
    fs::create_dir_all(agents.join(tricky)).unwrap();
    fs::write(agents.join(tricky).join("evolgit-agent"), "old").unwrap();
    old_version(&fixture, "0.0.5");
    // A symlink and a file with version names are not version directories.
    let outside = fixture.dir.path("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep"), "keep").unwrap();
    std::os::unix::fs::symlink(&outside, agents.join("0.0.9")).unwrap();
    fs::write(agents.join("0.0.8"), "a file").unwrap();

    let removed = fixture.installer("Debian", "0.1.0").prune(None).unwrap();

    assert_eq!(removed, ["0.0.5"]);
    assert_eq!(
        Fixture::entries(&agents),
        ["0.0.1\n0.0.2", "0.0.8", "0.0.9"]
    );
    assert_eq!(Fixture::entries(&outside), ["keep"]);
}

#[test]
fn older_versions_stay_when_the_new_agent_fails_the_handshake() {
    let fixture = Fixture::new();
    let old = fixture.agents().join("0.0.1");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("evolgit-agent"), "old").unwrap();
    // Speaks protocol 2, the one before the commit methods joined the agent; this client needs 4.
    let bundle = fixture.bundle("agent", 2, "a", 0);

    let error = fixture
        .installer("Debian", "0.2.0")
        .install(&bundle)
        .unwrap_err();

    assert_eq!(error.code, "protocol_mismatch");
    assert_eq!(Fixture::entries(&fixture.agents()), ["0.0.1", "0.2.0"]);
    assert!(old.join("evolgit-agent").exists());
}

#[test]
fn an_unknown_distribution_is_reported_and_nothing_is_written() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);

    let error = fixture
        .installer("NoSuchDistro", "0.1.0")
        .install(&bundle)
        .unwrap_err();

    assert_eq!(error.code, "distro_not_found");
    assert_eq!(fixture.calls(), ["printenv"]);
    assert!(!fixture.home().join(".local").exists());
}

#[test]
fn a_missing_wsl_launcher_is_wsl_unavailable() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let installer = Installer::via(
        "/nonexistent/wsl.exe",
        Vec::<String>::new(),
        "Debian",
        "0.1.0",
    );

    assert_eq!(code(installer.install(&bundle)), "wsl_unavailable");
}

#[test]
fn a_home_that_is_not_an_absolute_path_is_refused() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    fixture.switch("relative-home");

    let error = fixture
        .installer("Debian", "0.1.0")
        .install(&bundle)
        .unwrap_err();

    assert_eq!(error.code, "agent_failed");
    assert_eq!(fixture.calls(), ["printenv"]);
}

#[test]
fn a_version_that_is_not_a_plain_directory_name_is_refused_before_touching_wsl() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    for version in ["", ".", "..", "a/b", ".hidden", "1 0", "-rf", "a\nb"] {
        let result = fixture.installer("Debian", version).install(&bundle);
        assert_eq!(code(result), "agent_failed", "{version:?}");
    }
    assert!(fixture.calls().is_empty());
}

#[test]
fn the_copy_is_synced_to_disk_before_the_rename_and_a_failing_sync_stops_there() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    fixture.switch("fail-sync");

    let error = fixture
        .installer("Debian", "0.1.0")
        .install(&bundle)
        .unwrap_err();

    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("sync"), "{}", error.message);
    let calls = fixture.calls();
    assert!(calls.contains(&"sync".to_owned()));
    assert!(!calls.contains(&"mv".to_owned()), "{calls:?}");
    assert_eq!(
        Fixture::entries(&fixture.agents().join("0.1.0")),
        [] as [&str; 0]
    );
}

#[test]
fn a_directory_at_the_final_path_does_not_swallow_the_temporary_file() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let final_path = fixture.agents().join("0.1.0/evolgit-agent");
    fs::create_dir_all(&final_path).unwrap();

    let error = fixture
        .installer("Debian", "0.1.0")
        .install(&bundle)
        .unwrap_err();

    assert_eq!(error.code, "agent_failed");
    assert!(final_path.is_dir());
    // Nothing went into the directory, and no temporary file is left.
    assert_eq!(Fixture::entries(&final_path), [] as [&str; 0]);
    assert_eq!(
        Fixture::entries(&fixture.agents().join("0.1.0")),
        ["evolgit-agent"]
    );
}

#[test]
fn a_symlink_to_a_directory_at_the_final_path_is_replaced_not_followed() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let outside = fixture.dir.path("outside");
    fs::create_dir(&outside).unwrap();
    let version_dir = fixture.agents().join("0.1.0");
    fs::create_dir_all(&version_dir).unwrap();
    std::os::unix::fs::symlink(&outside, version_dir.join("evolgit-agent")).unwrap();

    let installed = fixture
        .installer("Debian", "0.1.0")
        .install(&bundle)
        .unwrap();

    assert_eq!(Fixture::entries(&outside), [] as [&str; 0]);
    assert_eq!(Fixture::entries(&version_dir), MARKED);
    let meta = fs::symlink_metadata(&installed.path).unwrap();
    assert!(
        meta.is_file(),
        "the symlink itself was replaced by the agent"
    );
}

#[test]
fn a_missing_or_silent_sha256sum_is_reported_as_such_not_as_a_mismatch() {
    for switch in ["sha256sum-missing", "sha256sum-silent"] {
        let fixture = Fixture::new();
        let bundle = fixture.bundle("agent", 4, "a", 0);
        fixture.switch(switch);

        let error = fixture
            .installer("Debian", "0.1.0")
            .install(&bundle)
            .unwrap_err();

        assert_eq!(error.code, "agent_failed", "{switch}");
        assert!(
            error
                .message
                .contains("sha256sum unavailable or produced no checksum"),
            "{switch}: {}",
            error.message
        );
        assert!(!error.message.contains("mismatch"), "{switch}");
        let calls = fixture.calls();
        assert!(!calls.contains(&"chmod".to_owned()) && !calls.contains(&"mv".to_owned()));
        assert_eq!(
            Fixture::entries(&fixture.agents().join("0.1.0")),
            [] as [&str; 0],
            "{switch}"
        );
    }
}

/// An older version as an install left it long ago: the agent and a marker
/// that matches it, past the default grace period of a prune.
fn old_version(fixture: &Fixture, name: &str) -> PathBuf {
    owned_version(&fixture.agents().join(name), "old")
}

/// `dir` holding `content` as the agent and its marker, 30 days old.
fn owned_version(dir: &Path, content: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("evolgit-agent"), content).unwrap();
    let sha = AgentBundle::open(dir.join("evolgit-agent")).unwrap();
    fs::write(
        dir.join(".evolgit-installed"),
        format!("{}\n", sha.sha256()),
    )
    .unwrap();
    age(
        &dir.join(".evolgit-installed"),
        Duration::from_secs(30 * 24 * 60 * 60),
    );
    dir.to_owned()
}

#[test]
fn a_version_directory_that_links_elsewhere_is_refused_before_anything_is_written() {
    let fixture = Fixture::new();
    let checkout = fixture.dir.path("checkout");
    fs::create_dir(&checkout).unwrap();
    fs::write(checkout.join("evolgit-agent"), "dev build").unwrap();
    fs::create_dir_all(fixture.agents()).unwrap();
    std::os::unix::fs::symlink(&checkout, fixture.agents().join("0.1.0")).unwrap();

    let result = fixture
        .installer("Debian", "0.1.0")
        .install(&fixture.bundle("agent", 4, "a", 0));

    assert!(result.unwrap_err().message.contains("outside"));
    assert_eq!(Fixture::entries(&checkout), ["evolgit-agent"]);
    assert_eq!(
        fs::read(checkout.join("evolgit-agent")).unwrap(),
        b"dev build"
    );
}

#[test]
fn cleanup_leaves_directories_with_unexpected_contents_intact() {
    let fixture = Fixture::new();
    let ours = old_version(&fixture, "0.0.1");
    fs::write(ours.join(".evolgit-agent.backup"), "a user's backup").unwrap();
    old_version(&fixture, "0.0.2");
    let theirs = old_version(&fixture, "0.0.3");
    fs::create_dir(theirs.join(".git")).unwrap();

    let removed = fixture.installer("Debian", "0.1.0").prune(None).unwrap();

    assert_eq!(removed, ["0.0.2"]);
    assert!(ours.join(".evolgit-agent.backup").exists());
    // A checkout is left alone, whatever it has called `evolgit-agent`.
    assert_eq!(
        Fixture::entries(&theirs),
        [".evolgit-installed", ".git", "evolgit-agent"]
    );
    assert_eq!(fs::read(theirs.join("evolgit-agent")).unwrap(), b"old");
}

#[test]
fn a_stale_or_slow_agent_fails_before_it_is_promoted_and_before_cleanup() {
    // (what to replace in the fake agent, with what, what the error says)
    let cases = [
        (
            "\"agentVersion\":\"0.1.0\"",
            "\"agentVersion\":\"0.0.9\"",
            "0.0.9",
        ),
        ("read -r line\n", "sleep 2\nread -r line\n", "timed out"),
    ];
    for (from, to, says) in cases {
        let fixture = Fixture::new();
        let old = old_version(&fixture, "0.0.1");
        let script = fs::read_to_string(fixture.bundle("a", 4, "a", 0).path()).unwrap();
        fs::write(fixture.dir.path("b"), script.replacen(from, to, 1)).unwrap();
        let installer = fixture
            .installer("Debian", "0.1.0")
            .with_timeouts(Duration::from_millis(300), Duration::from_secs(5));

        let started = Instant::now();
        let error = installer
            .install(&AgentBundle::open(fixture.dir.path("b")).unwrap())
            .unwrap_err();

        assert_eq!(error.code, "agent_failed", "{to}");
        assert!(error.message.contains(says), "{}", error.message);
        assert!(started.elapsed() < Duration::from_millis(1500));
        assert!(old.join("evolgit-agent").exists());
        assert_eq!(
            Fixture::entries(&fixture.agents().join("0.1.0")),
            [] as [&str; 0]
        );
    }
}

#[test]
fn a_replacement_that_fails_its_handshake_leaves_the_working_agent_in_place() {
    let fixture = Fixture::new();
    let installer = fixture.installer("Debian", "0.1.0");
    let working = installer
        .install(&fixture.bundle("agent-a", 4, "a", 0))
        .unwrap();

    let error = installer
        .install(&fixture.bundle("agent-b", 2, "b", 0))
        .unwrap_err();

    assert_eq!(error.code, "protocol_mismatch");
    let agent = fixture.dir.path("agent-a");
    assert_eq!(fs::read(&working.path).unwrap(), fs::read(agent).unwrap());
    assert_eq!(
        Fixture::entries(Path::new(&working.path).parent().unwrap()),
        MARKED
    );
    AgentClient::new(installer.launcher(&working))
        .ensure_started()
        .unwrap();
}

#[test]
fn a_linked_version_directory_is_refused_even_when_its_agent_already_matches() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let old = old_version(&fixture, "0.0.1");
    let checkout = fixture.dir.path("checkout");
    fs::create_dir(&checkout).unwrap();
    fs::copy(bundle.path(), checkout.join("evolgit-agent")).unwrap();
    fs::set_permissions(
        checkout.join("evolgit-agent"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    std::os::unix::fs::symlink(&checkout, fixture.agents().join("0.1.0")).unwrap();

    let error = fixture
        .installer("Debian", "0.1.0")
        .install(&bundle)
        .unwrap_err();

    assert!(error.message.contains("outside"), "{}", error.message);
    // Nothing was probed (the agent path would show as a call) and nothing removed.
    assert!(fixture.calls().iter().all(|call| !call.starts_with('/')));
    assert!(old.join("evolgit-agent").exists());
}

#[test]
fn something_added_just_before_the_delete_survives_and_the_directory_stays() {
    let fixture = Fixture::new();
    let old = old_version(&fixture, "0.0.1");
    fixture.switch("race");

    let removed = fixture.installer("Debian", "0.1.0").prune(None).unwrap();

    assert!(removed.is_empty());
    assert_eq!(Fixture::entries(&old), ["late.txt"]);
}

#[test]
fn a_home_that_ends_in_a_space_is_kept_as_it_is() {
    let fixture = Fixture::new();
    fs::write(fixture.state().join("home-name"), "spacey ").unwrap();
    fs::create_dir(fixture.state().join("spacey ")).unwrap();

    let installed = fixture
        .installer("Debian", "0.1.0")
        .install(&fixture.bundle("agent", 4, "a", 0))
        .unwrap();

    let expected = format!("{}/spacey /.local", fixture.state().display());
    assert!(installed.path.starts_with(&expected), "{}", installed.path);
    assert!(Path::new(&installed.path).is_file());
}

#[test]
fn a_missing_realpath_is_reported_by_name_and_nothing_is_written() {
    let fixture = Fixture::new();
    fixture.switch("realpath-missing");

    let error = fixture
        .installer("Debian", "0.1.0")
        .install(&fixture.bundle("agent", 4, "a", 0))
        .unwrap_err();

    assert_eq!(error.code, "agent_failed");
    assert!(
        error.message.contains("realpath unavailable"),
        "{}",
        error.message
    );
    assert!(!fixture.calls().contains(&"mktemp".to_owned()));
}

#[test]
fn a_linked_ancestor_is_refused_before_anything_is_created() {
    for linked in [".local/share", ".local/share/evolgit"] {
        let fixture = Fixture::new();
        let outside = fixture.dir.path("outside");
        fs::create_dir(&outside).unwrap();
        let link = fixture.home().join(linked);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&outside, &link).unwrap();

        let result = fixture
            .installer("Debian", "0.1.0")
            .install(&fixture.bundle("agent", 4, "a", 0));

        assert!(result.unwrap_err().message.contains("outside"), "{linked}");
        assert_eq!(Fixture::entries(&outside), [] as [&str; 0], "{linked}");
    }
}

#[test]
fn a_symlink_at_the_final_path_is_replaced_by_the_verified_file() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let target = fixture.dir.path("elsewhere");
    fs::copy(bundle.path(), &target).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
    let version_dir = fixture.agents().join("0.1.0");
    fs::create_dir_all(&version_dir).unwrap();
    std::os::unix::fs::symlink(&target, version_dir.join("evolgit-agent")).unwrap();
    let installer = fixture.installer("Debian", "0.1.0");

    let installed = installer.install(&bundle).unwrap();

    assert!(installed.copied);
    let meta = fs::symlink_metadata(&installed.path).unwrap();
    assert!(meta.is_file());
    assert_eq!(
        fs::read(&installed.path).unwrap(),
        fs::read(bundle.path()).unwrap()
    );
    assert_eq!(fs::read(&target).unwrap(), fs::read(bundle.path()).unwrap());
    // The agent does not depend on the old link target any more.
    fs::remove_file(&target).unwrap();
    AgentClient::new(installer.launcher(&installed))
        .ensure_started()
        .unwrap();
}

#[test]
fn only_a_directory_whose_marker_matches_its_agent_is_cleaned_up() {
    let fixture = Fixture::new();
    // Nothing but an unrelated file of that name: not ours, no marker.
    let foreign = fixture.agents().join("0.0.1");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("evolgit-agent"), "not ours").unwrap();
    // A marker that does not match the file next to it.
    let changed = old_version(&fixture, "0.0.2");
    fs::write(changed.join("evolgit-agent"), "changed since").unwrap();
    // One made by a previous install (an agent of that version).
    let first = fixture.bundle("first", 4, "a", 0);
    let first = fs::read_to_string(first.path()).unwrap();
    let first = first.replace("\"agentVersion\":\"0.1.0\"", "\"agentVersion\":\"0.0.3\"");
    fs::write(fixture.dir.path("first"), first).unwrap();
    let old = AgentBundle::open(fixture.dir.path("first")).unwrap();
    fixture.installer("Debian", "0.0.3").install(&old).unwrap();
    assert_eq!(Fixture::entries(&fixture.agents().join("0.0.3")), MARKED);
    age(
        &fixture.agents().join("0.0.3/.evolgit-installed"),
        Duration::from_secs(30 * 24 * 60 * 60),
    );

    let removed = fixture.installer("Debian", "0.1.0").prune(None).unwrap();

    assert_eq!(removed, ["0.0.3"]);
    assert_eq!(
        fs::read(foreign.join("evolgit-agent")).unwrap(),
        b"not ours"
    );
    assert_eq!(Fixture::entries(&changed), MARKED);
    assert_eq!(
        fs::read(changed.join("evolgit-agent")).unwrap(),
        b"changed since"
    );
}

fn bundle_of(fixture: &Fixture, version: &str) -> AgentBundle {
    let script = fs::read_to_string(fixture.bundle("base", 4, "a", 0).path()).unwrap();
    let path = fixture.dir.path(&format!("agent-{version}"));
    fs::write(
        &path,
        script.replace("\"0.1.0\"", &format!("\"{version}\"")),
    )
    .unwrap();
    AgentBundle::open(path).unwrap()
}

#[test]
fn installs_of_different_versions_keep_each_other_whatever_the_order() {
    for order in [["0.1.0", "0.2.0"], ["0.2.0", "0.1.0"]] {
        let fixture = Fixture::new();
        let launchers: Vec<_> = order
            .iter()
            .map(|version| {
                let installer = fixture.installer("Debian", version);
                let installed = installer.install(&bundle_of(&fixture, version)).unwrap();
                installer.launcher(&installed)
            })
            .collect();

        // Both agents start: the later install did not remove the earlier one.
        for launcher in launchers {
            AgentClient::new(launcher).ensure_started().unwrap();
        }
        assert_eq!(Fixture::entries(&fixture.agents()), ["0.1.0", "0.2.0"]);
    }
}

#[test]
fn an_older_install_that_is_still_running_survives_a_newer_one_that_finishes_first() {
    let fixture = Fixture::new();
    // The older install stops at its temporary file, which it created itself,
    // and stays there until the newer install has returned.
    fs::write(fixture.state().join("gate"), "mktemp /0.1.0/").unwrap();
    let older_bundle = bundle_of(&fixture, "0.1.0");
    let newer_bundle = bundle_of(&fixture, "0.2.0");
    let older = fixture.installer("Debian", "0.1.0");
    let newer = fixture.installer("Debian", "0.2.0");
    let older_returned = AtomicBool::new(false);

    let (older_result, newer_result, older_returned_first) = thread::scope(|scope| {
        let running = scope.spawn(|| {
            let result = older.install(&older_bundle);
            older_returned.store(true, Ordering::SeqCst);
            result
        });
        let started = Instant::now();
        while !fixture.state().join("reached").exists() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "the older install never reached its gate"
            );
            thread::sleep(Duration::from_millis(5));
        }
        let newer_result = newer.install(&newer_bundle);
        let older_returned_first = older_returned.load(Ordering::SeqCst);
        fixture.switch("release");
        (running.join().unwrap(), newer_result, older_returned_first)
    });

    assert!(!older_returned_first, "the older install was not held");
    let (older_installed, newer_installed) = (older_result.unwrap(), newer_result.unwrap());
    for (installer, installed) in [(&older, &older_installed), (&newer, &newer_installed)] {
        AgentClient::new(installer.launcher(installed))
            .ensure_started()
            .unwrap();
    }
    for version in ["0.1.0", "0.2.0"] {
        assert_eq!(Fixture::entries(&fixture.agents().join(version)), MARKED);
    }
}

#[test]
fn a_marker_that_cannot_be_written_does_not_fail_the_install() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let dir = fixture.agents().join("0.1.0");
    // A directory where the marker goes: the rename onto it fails.
    fs::create_dir_all(dir.join(".evolgit-installed")).unwrap();
    let installer = fixture.installer("Debian", "0.1.0");

    let first = installer.install(&bundle).unwrap();
    let again = installer.install(&bundle).unwrap();

    assert!(first.copied && !first.marker_written);
    assert!(!again.copied && !again.marker_written);
    AgentClient::new(installer.launcher(&first))
        .ensure_started()
        .unwrap();
    // No temporary file is left behind either.
    assert_eq!(Fixture::entries(&dir), MARKED);
}

#[test]
fn only_posix_tools_and_options_are_needed_to_install_reuse_and_clean_up() {
    let fixture = Fixture::new();
    fixture.switch("path-only-tools");
    let old = old_version(&fixture, "0.0.1");
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let installer = fixture.installer("Debian", "0.1.0");

    let first = installer.install(&bundle).unwrap();
    let second = installer.install(&bundle).unwrap();

    assert!(first.copied && !second.copied);
    assert_eq!(installer.prune(None).unwrap(), ["0.0.1"]);
    assert!(!old.exists());
}

fn real_agent_binary() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let output = Command::new(cargo)
                .args("build -p evolgit-agent --offline --message-format=json".split(' '))
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            let binary = stdout
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .filter(|message| message["target"]["name"] == "evolgit-agent")
                .find_map(|message| message["executable"].as_str().map(PathBuf::from));
            match binary {
                Some(binary) if output.status.success() => binary,
                _ => panic!(
                    "building evolgit-agent: {}",
                    String::from_utf8_lossy(&output.stderr)
                ),
            }
        })
        .clone()
}

#[test]
fn the_installed_path_is_what_the_client_launches() {
    let fixture = Fixture::new();
    let real = real_agent_binary();
    let bundle = AgentBundle::open(&real).unwrap();
    let installer = fixture.installer("Debian", AGENT_VERSION);

    let installed = installer.install(&bundle).unwrap();

    // The version directory is the agent's own version.
    let reported = Command::new(&installed.path)
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&reported.stdout).trim(),
        format!("evolgit-agent {AGENT_VERSION}")
    );
    let client = AgentClient::new(installer.launcher(&installed));
    client.ensure_started().unwrap();
    assert_eq!(client.state(), AgentState::Ready);
}

#[test]
fn the_production_installer_launches_the_installed_path_through_wsl_exe() {
    let installed = Installed {
        distro: "Debian".into(),
        version: "0.1.0".into(),
        path: "/home/u/.local/share/evolgit/agent/0.1.0/evolgit-agent".into(),
        copied: true,
        marker_written: true,
    };
    let launcher = Installer::new("Debian", "0.1.0").launcher(&installed);
    let direct = Launcher::wsl("Debian", &installed.path);
    assert_eq!(launcher.program(), direct.program());
    assert_eq!(launcher.args(), direct.args());
    assert_eq!(launcher.program().to_str(), Some("wsl.exe"));
}

#[test]
fn sha256_matches_the_nist_test_vectors() {
    let dir = TempDir::new();
    let digest = |bytes: &[u8]| {
        let file = dir.path("input");
        fs::write(&file, bytes).unwrap();
        AgentBundle::open(file).unwrap().sha256().to_owned()
    };
    assert_eq!(
        digest(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        digest(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    // One million "a": longer than any read buffer.
    assert_eq!(
        digest(&vec![b'a'; 1_000_000]),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

/// Every file and directory under `dir`, with the size of files: a read-only
/// probe must leave exactly this unchanged.
fn tree(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(read) = fs::read_dir(&next) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).unwrap();
            found.push(format!("{} {}", path.display(), meta.len()));
            if meta.is_dir() {
                pending.push(path);
            }
        }
    }
    found.sort();
    found
}

#[test]
fn the_installed_version_is_the_newest_one_the_installer_owns_and_nothing_is_written() {
    let fixture = Fixture::new();
    old_version(&fixture, "0.0.9");
    old_version(&fixture, "0.1.0");
    // Not the installer's: no marker, then a marker that does not match.
    let foreign = fixture.agents().join("0.2.0");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("evolgit-agent"), "not ours").unwrap();
    let changed = old_version(&fixture, "0.3.0");
    fs::write(changed.join("evolgit-agent"), "changed since").unwrap();
    let before = tree(&fixture.home());

    let found = fixture
        .installer("Debian", "0.1.0")
        .installed_version()
        .unwrap();

    assert_eq!(found.as_deref(), Some("0.1.0"));
    assert_eq!(tree(&fixture.home()), before, "the probe wrote something");
    // Only reading programs ran.
    for call in fixture.calls() {
        assert!(
            ["printenv", "test", "find", "sha256sum", "head"].contains(&call.as_str()),
            "{call}"
        );
    }
}

#[test]
fn an_owned_version_older_than_the_bundled_one_is_reported_as_it_is() {
    let fixture = Fixture::new();
    old_version(&fixture, "0.0.9");

    let found = fixture
        .installer("Debian", "0.1.0")
        .installed_version()
        .unwrap();

    assert_eq!(found.as_deref(), Some("0.0.9"));
}

#[test]
fn nothing_installed_is_none_and_does_not_create_the_directories() {
    let fixture = Fixture::new();
    let installer = fixture.installer("Debian", "0.1.0");

    assert_eq!(installer.installed_version().unwrap(), None);
    assert!(!fixture.home().join(".local").exists());

    // A directory that is not the installer's is not an installation either.
    let foreign = fixture.agents().join("0.1.0");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("evolgit-agent"), "not ours").unwrap();
    assert_eq!(installer.installed_version().unwrap(), None);
}

#[test]
fn a_check_that_fails_is_an_error_not_an_absence() {
    // The agent is installed, so a command that cannot say so is not "nothing installed".
    for program in ["sha256sum", "head", "find"] {
        let fixture = Fixture::new();
        old_version(&fixture, "0.1.0");
        fixture.switch(&format!("fail-{program}"));

        let error = fixture
            .installer("Debian", "0.1.0")
            .installed_version()
            .unwrap_err();

        assert_eq!(error.code, "agent_failed", "{program}");
        assert!(
            error.message.contains("it failed"),
            "{program}: {}",
            error.message
        );
    }
}

#[test]
fn a_test_that_cannot_answer_does_not_make_the_agent_absent() {
    let fixture = Fixture::new();
    fixture.switch("fail-test");

    // Nothing is installed, but `test` failing is not how absence is told.
    let error = fixture
        .installer("Debian", "0.1.0")
        .installed_version()
        .unwrap_err();
    assert_eq!(error.code, "agent_failed");
}

#[test]
fn a_check_that_hangs_is_an_error_not_an_absence() {
    for program in ["sha256sum", "head"] {
        let fixture = Fixture::new();
        old_version(&fixture, "0.1.0");
        fs::write(fixture.state().join("hang"), format!("{program} 1 30")).unwrap();
        let installer = fixture
            .installer("Debian", "0.1.0")
            .with_timeouts(Duration::from_millis(300), Duration::from_secs(30));
        let started = Instant::now();

        let error = installer.installed_version().unwrap_err();

        assert!(started.elapsed() < Duration::from_secs(10), "{program}");
        assert!(
            error.message.contains("timed out"),
            "{program}: {}",
            error.message
        );
    }
}

#[test]
fn a_directory_without_agent_or_marker_is_not_ours_but_not_an_error() {
    let fixture = Fixture::new();
    let empty = fixture.agents().join("0.1.0");
    fs::create_dir_all(&empty).unwrap();
    let installer = fixture.installer("Debian", "0.1.0");
    assert_eq!(installer.installed_version().unwrap(), None);

    // The agent without its marker.
    fs::write(empty.join("evolgit-agent"), "x").unwrap();
    assert_eq!(installer.installed_version().unwrap(), None);
}

#[test]
fn the_probe_reports_a_missing_distribution_and_stops_at_its_deadline() {
    let fixture = Fixture::new();
    assert_eq!(
        code(
            fixture
                .installer("NoSuchDistro", "0.1.0")
                .installed_version()
        ),
        "distro_not_found"
    );

    // The home lookup gets the request deadline, not the start one: nothing is started.
    let fixture = Fixture::new();
    fs::write(fixture.state().join("hang"), "printenv 1 30").unwrap();
    let installer = fixture
        .installer("Debian", "0.1.0")
        .with_timeouts(Duration::from_millis(300), Duration::from_secs(30));
    let started = Instant::now();
    let error = installer.installed_version().unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("timed out"), "{}", error.message);
}

#[test]
fn a_scan_that_fails_after_the_directory_exists_is_an_error_not_an_absence() {
    let fixture = Fixture::new();
    old_version(&fixture, "0.1.0");
    fixture.switch("find-fails");

    let error = fixture
        .installer("Debian", "0.1.0")
        .installed_version()
        .unwrap_err();

    assert_eq!(error.code, "agent_failed");
    assert!(error.message.contains("cannot read"), "{}", error.message);
    // Only a directory that is not there means "not installed".
    fs::remove_dir_all(fixture.home().join(".local")).unwrap();
    assert_eq!(
        fixture
            .installer("Debian", "0.1.0")
            .installed_version()
            .unwrap(),
        None
    );
}

/// The marker of `dir` and the digest it should hold.
fn marker_of(dir: &Path) -> (PathBuf, String) {
    let marker = dir.join(".evolgit-installed");
    let text = fs::read_to_string(&marker).unwrap();
    (marker, text.trim().to_owned())
}

#[test]
fn the_marker_is_read_with_a_bound_and_an_oversized_one_is_not_ours() {
    let fixture = Fixture::new();
    let dir = old_version(&fixture, "0.0.9");
    let (marker, digest) = marker_of(&dir);
    // The digest first, then far more than any marker holds.
    fs::write(&marker, format!("{digest}\n{}", "x".repeat(1 << 20))).unwrap();
    let installer = fixture.installer("Debian", "0.1.0");

    assert_eq!(installer.installed_version().unwrap(), None);
    assert!(installer.prune(None).unwrap().is_empty());

    let reads: Vec<String> = fixture
        .log("args.log")
        .into_iter()
        .filter(|line| line.ends_with(".evolgit-installed"))
        .filter(|line| line.starts_with("head ") || line.starts_with("cat "))
        .collect();
    assert!(!reads.is_empty());
    for line in reads {
        let mut words = line.split(' ');
        assert_eq!(words.next(), Some("head"), "{line}");
        assert_eq!(words.next(), Some("-c"), "{line}");
        let bytes: u64 = words.next().unwrap().parse().unwrap();
        // One byte past what a marker can be: a read that fills it is malformed.
        assert_eq!(bytes, 129, "{line}");
    }
    assert_eq!(Fixture::entries(&dir), MARKED);
}

#[test]
fn a_marker_padded_with_blanks_up_to_the_cap_is_malformed_and_rewritten() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let installer = fixture.installer("Debian", "0.1.0");
    installer.install(&bundle).unwrap();
    let (marker, digest) = marker_of(&fixture.agents().join("0.1.0"));
    // The digest, blanks through byte 128, then something else.
    fs::write(&marker, format!("{digest}{}x", " ".repeat(64))).unwrap();
    assert_eq!(installer.installed_version().unwrap(), None);

    let again = installer.install(&bundle).unwrap();

    assert!(!again.copied && again.marker_written);
    assert_eq!(fs::read_to_string(marker).unwrap(), format!("{digest}\n"));
}

#[test]
fn a_failing_regular_file_check_stops_before_the_marker_is_read() {
    let fixture = Fixture::new();
    fixture.switch("fail-find");

    let installed = fixture
        .installer("Debian", "0.1.0")
        .install(&fixture.bundle("agent", 4, "a", 0))
        .unwrap();

    // Not knowing what is at the marker path, it is written and never read.
    assert!(installed.marker_written);
    assert!(!fixture.calls().contains(&"head".to_owned()));
}

/// Replaces the marker of `dir` with something that is not a regular file.
fn irregular_marker(fixture: &Fixture, dir: &Path, kind: &str) {
    let (marker, digest) = marker_of(dir);
    fs::remove_file(&marker).unwrap();
    match kind {
        "directory" => fs::create_dir(&marker).unwrap(),
        "symlink" => {
            // A link to a file that holds exactly the right digest.
            let target = fixture.dir.path("marker-target");
            fs::write(&target, format!("{digest}\n")).unwrap();
            std::os::unix::fs::symlink(&target, &marker).unwrap();
        }
        "fifo" => {
            let made = Command::new("mkfifo").arg(&marker).status().unwrap();
            assert!(made.success());
        }
        other => panic!("{other}"),
    }
}

#[test]
fn a_marker_that_is_not_a_regular_file_is_rejected_without_being_read() {
    for kind in ["directory", "symlink", "fifo"] {
        let fixture = Fixture::new();
        let dir = old_version(&fixture, "0.1.0");
        irregular_marker(&fixture, &dir, kind);
        // A reader of the fifo would wait for its deadline.
        let installer = fixture
            .installer("Debian", "0.1.0")
            .with_timeouts(Duration::from_millis(500), Duration::from_secs(30));
        let started = Instant::now();

        assert_eq!(installer.installed_version().unwrap(), None, "{kind}");
        assert!(installer.prune(None).unwrap().is_empty(), "{kind}");

        assert!(started.elapsed() < Duration::from_secs(5), "{kind}");
        let read = fixture
            .log("args.log")
            .into_iter()
            .any(|line| line.ends_with(".evolgit-installed") && !line.starts_with("find "));
        assert!(!read, "{kind}: the marker was read");
    }
}

#[test]
fn installing_replaces_a_marker_that_is_a_link_without_reading_or_following_it() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let installer = fixture.installer("Debian", "0.1.0");
    let first = installer.install(&bundle).unwrap();
    assert!(first.marker_written);
    let dir = fixture.agents().join("0.1.0");
    irregular_marker(&fixture, &dir, "symlink");
    let target = fixture.dir.path("marker-target");
    fixture.forget_calls();

    let again = installer.install(&bundle).unwrap();

    assert!(!again.copied && again.marker_written);
    let marker = dir.join(".evolgit-installed");
    assert!(fs::symlink_metadata(&marker).unwrap().is_file());
    // What the link pointed to was not written through.
    assert_eq!(
        fs::read_to_string(target).unwrap().trim(),
        marker_of(&dir).1
    );
    assert_eq!(Fixture::entries(&dir), MARKED);
}

/// Makes `path` look `age` old.
fn age(path: &Path, age: Duration) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::now() - age)
        .unwrap();
}

#[test]
fn a_temporary_file_orphaned_by_a_failed_install_is_swept_by_the_next_one() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let installer = fixture.installer("Debian", "0.1.0");
    let dir = fixture.agents().join("0.1.0");
    // The copy is corrupted and the launcher cannot even remove the temporary file.
    fixture.switch("corrupt");
    fixture.switch("fail-rm");
    assert!(installer.install(&bundle).is_err());
    // The failure path did try to clean up.
    assert!(fixture.calls().contains(&"rm".to_owned()));
    let orphans: Vec<String> = Fixture::entries(&dir);
    assert_eq!(orphans.len(), 1, "{orphans:?}");
    assert!(orphans[0].starts_with(".evolgit-agent."));
    fixture.switch_off("corrupt");
    fixture.switch_off("fail-rm");

    // A recent one may be another instance's install in progress: it stays.
    installer.install(&bundle).unwrap();
    assert_eq!(
        Fixture::entries(&dir).len(),
        3,
        "{:?}",
        Fixture::entries(&dir)
    );

    // An old one is an orphan.
    age(&dir.join(&orphans[0]), Duration::from_secs(2 * 60 * 60));
    let again = installer.install(&bundle).unwrap();
    assert!(!again.copied);
    assert_eq!(Fixture::entries(&dir), MARKED);
}

#[test]
fn the_sweep_only_removes_old_regular_files_with_the_installers_temporary_names() {
    let fixture = Fixture::new();
    let bundle = fixture.bundle("agent", 4, "a", 0);
    let installer = fixture.installer("Debian", "0.1.0");
    installer.install(&bundle).unwrap();
    let dir = fixture.agents().join("0.1.0");
    let long_ago = Duration::from_secs(3 * 60 * 60);

    // The final files, old.
    age(&dir.join("evolgit-agent"), long_ago);
    age(&dir.join(".evolgit-installed"), long_ago);
    // Other names, old.
    for name in [
        ".evolgit-agent.",
        ".evolgit-agent.abc",
        ".evolgit-agent.abcdefg",
        // Six characters, but not what `mktemp` generates.
        ".evolgit-agent.bak_01",
        ".evolgit-agent.ab-cd1",
        "notes.txt",
    ] {
        fs::write(dir.join(name), "keep").unwrap();
        age(&dir.join(name), long_ago);
    }
    // A directory and a link with a temporary name.
    fs::create_dir(dir.join(".evolgit-agent.dirdir")).unwrap();
    std::os::unix::fs::symlink("evolgit-agent", dir.join(".evolgit-agent.linkln")).unwrap();
    // The one to sweep.
    fs::write(dir.join(".evolgit-agent.Ab3dEf"), "orphan").unwrap();
    age(&dir.join(".evolgit-agent.Ab3dEf"), long_ago);

    installer.install(&bundle).unwrap();

    assert_eq!(
        Fixture::entries(&dir),
        [
            ".evolgit-agent.",
            ".evolgit-agent.ab-cd1",
            ".evolgit-agent.abc",
            ".evolgit-agent.abcdefg",
            ".evolgit-agent.bak_01",
            ".evolgit-agent.dirdir",
            ".evolgit-agent.linkln",
            ".evolgit-installed",
            "evolgit-agent",
            "notes.txt",
        ]
    );
    assert!(Path::new(&installer.install(&bundle).unwrap().path).is_file());
}

/// T11 (a): coordinated prune. Containment, ownership, the age of the marker
/// and "is a process running this binary" all have to allow a removal.
fn deleted_anything(fixture: &Fixture) -> bool {
    fixture
        .log("args.log")
        .iter()
        .any(|call| call.contains(" -delete") || call.starts_with("rmdir "))
}

#[test]
fn prune_refuses_an_agents_directory_that_resolves_outside_the_home() {
    // Where the link is, and what the link target holds below it.
    for (link, below) in [
        (".local", "share/evolgit/agent"),
        (".local/share", "evolgit/agent"),
        (".local/share/evolgit", "agent"),
        (".local/share/evolgit/agent", ""),
    ] {
        let fixture = Fixture::new();
        let outside = fixture.dir.path("outside");
        let theirs = owned_version(&outside.join(below).join("0.0.1"), "someone else's");
        let link = fixture.home().join(link);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&outside, &link).unwrap();

        let error = fixture
            .installer("Debian", "0.1.0")
            .prune(None)
            .unwrap_err();

        assert!(error.message.contains("outside"), "{link:?}: {error:?}");
        assert_eq!(Fixture::entries(&theirs), MARKED, "{link:?}");
        assert!(!deleted_anything(&fixture), "{link:?}");
    }
}

#[test]
fn a_home_without_an_agents_directory_has_nothing_to_prune_and_gets_nothing_created() {
    let fixture = Fixture::new();

    let removed = fixture.installer("Debian", "0.1.0").prune(None).unwrap();

    assert!(removed.is_empty());
    assert!(Fixture::entries(&fixture.home()).is_empty());
}

/// A process whose command line holds the agent's path, killed and reaped when
/// it is dropped, so that a failing assertion cannot leave it behind.
struct RunningAgent(Option<std::process::Child>);

impl RunningAgent {
    fn start(agent: &Path) -> Self {
        // `sh <path>`: no exec of a file this process just wrote.
        let child = Command::new("/bin/sh")
            .arg(agent)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        Self(Some(child))
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for RunningAgent {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A version whose agent waits for its stdin, as `owned_version` leaves it.
fn waiting_version(dir: &Path) -> PathBuf {
    owned_version(dir, "#!/bin/sh\nread -r _\n")
}

#[test]
fn a_version_whose_binary_is_running_is_never_removed() {
    let fixture = Fixture::new();
    let busy = waiting_version(&fixture.agents().join("0.0.1"));
    let idle = old_version(&fixture, "0.0.2");
    let mut agent = RunningAgent::start(&busy.join("evolgit-agent"));
    let installer = fixture.installer("Debian", "0.1.0");

    let removed = installer.prune(None).unwrap();

    assert_eq!(removed, ["0.0.2"]);
    assert_eq!(Fixture::entries(&busy), MARKED);
    assert!(!idle.exists());
    // Once nothing runs it, it is an ordinary old version.
    agent.stop();
    assert_eq!(installer.prune(None).unwrap(), ["0.0.1"]);
    assert!(!busy.exists());
}

#[test]
fn a_binary_in_a_home_with_regex_characters_is_still_seen_as_running() {
    let fixture = Fixture::new();
    let name = "h(o)+m[e] 1.x";
    fs::write(fixture.state().join("home-name"), name).unwrap();
    let agents = fixture
        .state()
        .join(name)
        .join(".local/share/evolgit/agent");
    let busy = waiting_version(&agents.join("0.0.1"));
    let _agent = RunningAgent::start(&busy.join("evolgit-agent"));

    let removed = fixture.installer("Debian", "0.1.0").prune(None).unwrap();

    assert!(removed.is_empty());
    assert_eq!(Fixture::entries(&busy), MARKED);
}

#[test]
fn a_check_for_running_processes_that_fails_removes_nothing() {
    let fixture = Fixture::new();
    let old = old_version(&fixture, "0.0.1");
    fixture.switch("fail-pgrep");

    let removed = fixture.installer("Debian", "0.1.0").prune(None).unwrap();

    assert!(removed.is_empty());
    assert!(fixture.calls().contains(&"pgrep".to_owned()));
    assert_eq!(Fixture::entries(&old), MARKED);
}

/// Only `pgrep`'s exact "no match" answer (status 1, nothing printed) allows a
/// removal: any other status, a killed process or output keeps the version.
#[test]
fn only_the_exact_no_match_answer_of_the_process_check_allows_a_removal() {
    let fixture = Fixture::new();
    let wrapper = fixture.dir.path("pgrep-says.sh");
    fs::write(
        &wrapper,
        "if [ \"$6\" = pgrep ]; then\n  case \"$(cat \"$2/pgrep-says\")\" in\n    kill) kill -9 $$;;\n    out) echo 1234; exit 1;;\n    *) exit \"$(cat \"$2/pgrep-says\")\";;\n  esac\nfi\nexec /bin/sh \"$@\"\n",
    )
    .unwrap();
    let installer = Installer::via(
        "/bin/sh",
        [wrapper, fixture.dir.path("fake-wsl.sh"), fixture.state()],
        "Debian",
        "0.1.0",
    );
    let old = old_version(&fixture, "0.0.1");
    for says in ["2", "3", "127", "kill", "out", "0"] {
        fs::write(fixture.state().join("pgrep-says"), says).unwrap();
        assert!(installer.prune(None).unwrap().is_empty(), "{says}");
        assert_eq!(Fixture::entries(&old), MARKED, "{says}");
    }
    fs::write(fixture.state().join("pgrep-says"), "1").unwrap();
    assert_eq!(installer.prune(None).unwrap(), ["0.0.1"]);
}

#[test]
fn a_version_with_a_young_marker_stays_until_the_grace_period_has_passed() {
    let fixture = Fixture::new();
    let day = Duration::from_secs(24 * 60 * 60);
    let old = old_version(&fixture, "0.0.1");
    let recent = old_version(&fixture, "0.0.2");
    age(&recent.join(".evolgit-installed"), 6 * day);
    let just_installed = old_version(&fixture, "0.0.3");
    age(&just_installed.join(".evolgit-installed"), Duration::ZERO);

    let removed = fixture.installer("Debian", "0.1.0").prune(None).unwrap();

    assert_eq!(removed, ["0.0.1"]);
    assert!(!old.exists());
    assert_eq!(Fixture::entries(&recent), MARKED);
    assert_eq!(Fixture::entries(&just_installed), MARKED);

    // The period is the installer's to set: with one of a day, 6 days is old.
    let removed = fixture
        .installer("Debian", "0.1.0")
        .with_prune_grace(day)
        .prune(None)
        .unwrap();
    assert_eq!(removed, ["0.0.2"]);
    assert_eq!(Fixture::entries(&just_installed), MARKED);
}

#[test]
fn the_marker_age_is_the_one_of_the_marker_not_of_the_directory_or_the_agent() {
    let fixture = Fixture::new();
    let day = Duration::from_secs(24 * 60 * 60);
    let young = old_version(&fixture, "0.0.1");
    age(&young.join(".evolgit-installed"), day);
    // Old everything else: the agent file and the directory itself.
    age(&young.join("evolgit-agent"), 30 * day);
    fs::File::open(&young)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - 30 * day)
        .unwrap();

    let removed = fixture.installer("Debian", "0.1.0").prune(None).unwrap();

    assert!(removed.is_empty());
    assert_eq!(Fixture::entries(&young), MARKED);
}

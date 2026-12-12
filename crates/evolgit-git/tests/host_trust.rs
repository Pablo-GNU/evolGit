//! Managed clone probes. The environment overrides are serialized within this test binary.
#![cfg(unix)]
// Test helpers sit outside `#[test]` functions, where clippy.toml does not apply.
#![allow(clippy::unwrap_used)]

use evolgit_git::{
    ssh::{Acceptance, SshError},
    AcceptedKey, CancelToken, CloneFailure, CloneOutcome, ClonePlan, CloneRunner, CloneStatus,
    DestinationAfter, SshHostKeys, SshRemote,
};
use std::{
    env,
    ffi::OsString,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process,
    sync::{mpsc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HOST: &str = "git.example.invalid";
const URL: &str = "ssh://owner.name_1-test@git.example.invalid:2222/owner/repo.git";
const LINE: &str = "[git.example.invalid]:2222 ssh-ed25519 AAAA\n";
const GIT_STDERR: &[u8] = b"Cloning into 'repo'...\nHost key verification failed.\nfatal: Could not read from remote repository.\n\nPlease make sure you have the correct access rights\nand the repository exists.\n";

struct Fixture {
    root: PathBuf,
    bin: PathBuf,
    saved_env: Vec<(&'static str, Option<OsString>)>,
    _serial: MutexGuard<'static, ()>,
}

impl Fixture {
    fn new() -> Self {
        static SERIAL: Mutex<()> = Mutex::new(());
        let serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = env::temp_dir().join(format!("evolgit-host-trust-{}-{nonce}", process::id()));
        let bin = root.join("ssh tools");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&bin).unwrap();
        let keys = [
            "HOME",
            "PATH",
            "XDG_CONFIG_HOME",
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_NOSYSTEM",
            "GIT_CONFIG_SYSTEM",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_PARAMETERS",
            "GIT_SSH_VARIANT",
            "GIT_SSH_COMMAND",
            "GIT_SSH",
        ];
        let fixture = Self {
            root,
            bin,
            saved_env: keys
                .into_iter()
                .map(|key| (key, env::var_os(key)))
                .collect(),
            _serial: serial,
        };
        let old_path = env::var_os("PATH");
        for (key, _) in &fixture.saved_env {
            env::remove_var(key);
        }
        env::set_var("HOME", &fixture.root);
        let path = env::join_paths(
            std::iter::once(fixture.bin.clone()).chain(old_path.iter().flat_map(env::split_paths)),
        )
        .unwrap();
        env::set_var("PATH", path);
        env::set_var("GIT_CONFIG_GLOBAL", fixture.root.join("gitconfig"));
        env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        env::set_var("GIT_SSH_VARIANT", "ssh");
        fixture.config("");
        fixture.tool(
            "ssh",
            r#"
if [ "$1" = -G ]; then
    printf '%s\n' "$0" >> "$HOME/probe.log"
    printf '%s\n' "$@" > "$HOME/probe.args"
    printf '%s\n' 'hostname git.example.invalid' 'port 2222' \
        'globalknownhostsfile none' "userknownhostsfile $PWD/known_hosts"
    exit 0
fi
printf '%s\n' "$0" >> "$HOME/clone.log"
printf '%s\n' "$GIT_SSH_COMMAND" > "$HOME/clone.command"
echo 'Host key verification failed.' >&2
exit 255
"#,
        );
        fixture.tool(
            "ssh-keyscan",
            r#"
if [ -f "$HOME/gate" ] && mkdir "$HOME/gate-claimed" 2>/dev/null; then
    while [ ! -f "$HOME/release" ]; do
        sleep 0.02
    done
fi
printf '%s\n' '[git.example.invalid]:2222 ssh-ed25519 AAAA'
"#,
        );
        fixture.tool(
            "ssh-keygen",
            r#"
case "$1" in
    -E) printf '%s\n' '256 SHA256:fixture host (ED25519)';;
    -F) [ "$2" = '[git.example.invalid]:2222' ] || exit 2
        grep -F '[git.example.invalid]:2222 ' "$4";;
    *) exit 2;;
esac
"#,
        );
        fixture
    }

    fn config(&self, contents: &str) {
        fs::write(self.root.join("gitconfig"), contents).unwrap();
    }

    fn tool(&self, name: &str, body: &str) -> PathBuf {
        let path = self.bin.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn plan(&self, parent: &str) -> ClonePlan {
        let parent = self.root.join(parent);
        fs::create_dir_all(&parent).unwrap();
        ClonePlan::new(URL, parent, "repo").unwrap()
    }

    fn wait_for_gated_scan(&self) {
        let start = Instant::now();
        while !self.root.join("gate-claimed").exists() {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "accept did not start a scan"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for (key, value) in &self.saved_env {
            match value {
                Some(value) => env::set_var(key, value),
                None => env::remove_var(key),
            }
        }
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn reviewed(runner: &CloneRunner, plan: &ClonePlan) -> (SshRemote, AcceptedKey) {
    let outcome = runner.clone(plan, &CancelToken::new(), |_| {}).unwrap();
    let CloneStatus::HostKeyRequired { report } = outcome.status else {
        panic!("expected a managed review, got {:?}", outcome.status);
    };
    assert_eq!(report.user.as_deref(), Some("owner.name_1-test"));
    assert_eq!(
        report.user_known_hosts,
        Some(plan.parent.join("known_hosts"))
    );
    assert_eq!(outcome.output.stdout, b"");
    assert_eq!(outcome.output.stderr, b"");
    assert_eq!(outcome.disk, DestinationAfter::Nothing);
    assert!(!plan.destination().exists());
    let key = &report.keys[0];
    assert_eq!(key.fingerprint_sha256, "SHA256:fixture");
    (
        SshRemote::parse(&format!("ssh://{HOST}:2222/")).unwrap(),
        AcceptedKey::new(&key.key_type, &key.fingerprint_sha256),
    )
}

fn assert_git_failure(outcome: CloneOutcome, plan: &ClonePlan, failure: CloneFailure) {
    assert_eq!(
        outcome.status,
        CloneStatus::Failed {
            failure,
            code: Some(128)
        }
    );
    assert_eq!(outcome.output.stdout, b"");
    assert_eq!(outcome.output.stderr, GIT_STDERR);
    assert_eq!(outcome.disk, DestinationAfter::Nothing);
    assert!(!plan.destination().exists());
}

#[test]
fn one_resolved_ssh_with_spaces_serves_the_probe_and_git_and_trust_appends_once() {
    let fixture = Fixture::new();
    let runner = CloneRunner::new();
    let plan = fixture.plan("dest");
    let store = plan.parent.join("known_hosts");
    fs::write(&store, "# existing\n").unwrap();
    let (remote, key) = reviewed(&runner, &plan);
    assert_eq!(fs::read_to_string(&store).unwrap(), "# existing\n");
    assert_eq!(
        runner.accept_host_key(&remote, &key).unwrap(),
        Acceptance::Written {
            path: store.clone()
        }
    );
    assert_eq!(
        runner.accept_host_key(&remote, &key),
        Ok(Acceptance::AlreadyKnown)
    );
    assert_eq!(
        fs::read_to_string(&store).unwrap(),
        format!("# existing\n{LINE}")
    );
    let retried = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();
    assert_git_failure(retried, &plan, CloneFailure::HostKey);
    let expected = fixture.bin.join("ssh");
    for (log, calls) in [("probe.log", 4), ("clone.log", 1)] {
        let text = fs::read_to_string(fixture.root.join(log)).unwrap();
        assert_eq!(
            text.lines().map(Path::new).collect::<Vec<_>>(),
            vec![expected.as_path(); calls]
        );
    }
    assert_eq!(
        fs::read_to_string(fixture.root.join("clone.command")).unwrap(),
        format!(
            "'{}' -o BatchMode=yes -o StrictHostKeyChecking=yes -o UpdateHostKeys=no\n",
            expected.display()
        )
    );
    assert_eq!(
        fs::read_to_string(fixture.root.join("probe.args")).unwrap(),
        "-G\n-o\nBatchMode=yes\n-o\nStrictHostKeyChecking=yes\n-o\nUpdateHostKeys=no\n-p\n2222\n-l\nowner.name_1-test\ngit.example.invalid\n"
    );
}

#[test]
fn custom_ssh_owns_trust_but_config_is_not_probed_without_a_review() {
    let fixture = Fixture::new();
    let custom = fixture.tool(
        "custom-ssh",
        "echo 'Host key verification failed.' >&2; exit 255",
    );
    let quoted = format!("'{}'", custom.display());
    let plan = fixture.plan("dest");
    let store = plan.parent.join("known_hosts");
    fs::write(&store, "# existing\n").unwrap();
    let runner = CloneRunner::new();
    let remote = SshRemote::parse(URL).unwrap();
    let key = AcceptedKey::new("ssh-ed25519", "SHA256:fixture");
    for setting in ["GIT_SSH_COMMAND", "GIT_SSH", "core.sshCommand", "includeIf"] {
        fixture.config("");
        env::remove_var("GIT_SSH_COMMAND");
        env::remove_var("GIT_SSH");
        match setting {
            "GIT_SSH_COMMAND" => env::set_var(setting, &quoted),
            "GIT_SSH" => env::set_var(setting, &custom),
            "core.sshCommand" => fixture.config(&format!("[core]\nsshCommand = {quoted}\n")),
            _ => {
                fixture.config(&format!(
                    "[includeIf \"gitdir:{}/repo/.git\"]\npath = included\n",
                    plan.parent.display()
                ));
                fs::write(
                    fixture.root.join("included"),
                    format!("[core]\nsshCommand = {quoted}\n"),
                )
                .unwrap();
            }
        }
        let expected = match setting {
            "GIT_SSH_COMMAND" | "GIT_SSH" => SshError::ExternalTrustRequired,
            _ => SshError::ReviewStale,
        };
        let result = runner.accept_host_key(&remote, &key);
        assert_eq!(result, Err(expected), "{setting}");
        let result = runner.clone(&plan, &CancelToken::new(), |_| {}).unwrap();
        assert_git_failure(result, &plan, CloneFailure::ExternalHostTrust);
        assert_eq!(fs::read_to_string(&store).unwrap(), "# existing\n");
        assert!(!fixture.root.join("probe.log").exists());
    }
    fs::write(
        fixture.root.join("included"),
        "[user]\nemail = owner@example.invalid\n",
    )
    .unwrap();
    assert_eq!(
        runner.accept_host_key(&remote, &key),
        Err(SshError::ReviewStale)
    );
    reviewed(&runner, &plan);
    assert_eq!(fs::read_to_string(&store).unwrap(), "# existing\n");
}

#[test]
fn accept_without_a_review_does_not_probe_git_in_the_working_directory() {
    let fixture = Fixture::new();
    let repo = fixture.root.join("cwd");
    let initialized = process::Command::new("git")
        .args(["init", "--quiet"])
        .arg(&repo)
        .output()
        .unwrap();
    assert!(initialized.status.success(), "{initialized:?}");
    assert_eq!(initialized.stdout, b"");
    assert_eq!(initialized.stderr, b"");
    let configured = process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["config", "--local", "core.sshCommand", "ssh -F custom.conf"])
        .output()
        .unwrap();
    assert!(configured.status.success(), "{configured:?}");
    assert_eq!(configured.stdout, b"");
    assert_eq!(configured.stderr, b"");
    let config = fs::read(repo.join(".git/config")).unwrap();
    let git = fixture.tool(
        "counting-git",
        "echo invoked >> \"$HOME/git.log\"; exec git \"$@\"",
    );
    let remote = SshRemote::parse(URL).unwrap();
    let key = AcceptedKey::new("ssh-ed25519", "SHA256:fixture");
    let previous_cwd = env::current_dir().unwrap();
    env::set_current_dir(&repo).unwrap();
    let configured_git = CloneRunner::new()
        .with_program(git)
        .accept_host_key(&remote, &key);
    let missing_git = CloneRunner::new()
        .with_program(fixture.bin.join("missing-git"))
        .accept_host_key(&remote, &key);
    env::set_current_dir(previous_cwd).unwrap();

    assert_eq!(
        (
            configured_git,
            missing_git,
            fixture.root.join("git.log").exists()
        ),
        (
            Err(SshError::ReviewStale),
            Err(SshError::ReviewStale),
            false
        )
    );
    assert_eq!(fs::read(repo.join(".git/config")).unwrap(), config);
    assert!(!fixture.root.join("probe.log").exists());
    assert!(!repo.join("known_hosts").exists());
}

#[test]
fn an_invalid_ssh_user_is_refused_before_any_tool_runs() {
    let fixture = Fixture::new();
    let plan = fixture.plan("dest");
    let runner = CloneRunner::new().with_program(fixture.tool(
        "config-git",
        "echo invoked >> \"$HOME/git.log\"; exec git \"$@\"",
    ));
    for user in ["own%65r", "owner$()&"] {
        let mut unchecked = plan.clone();
        unchecked.source.ssh.as_mut().unwrap().user = Some(user.into());
        let error = runner
            .clone(&unchecked, &CancelToken::new(), |_| {})
            .unwrap_err();
        assert!(
            matches!(
                error,
                evolgit_git::CloneError::Ssh(SshError::InvalidUrl { .. })
            ),
            "{error:?}"
        );
        for path in [
            fixture.root.join("git.log"),
            fixture.root.join("probe.log"),
            plan.destination(),
            plan.parent.join("known_hosts"),
        ] {
            assert!(!path.exists(), "{path:?}");
        }
    }
}

#[test]
fn a_then_b_then_accept_then_a_reviews_the_latest_store_each_time() {
    let fixture = Fixture::new();
    let runner = CloneRunner::new();
    let a = fixture.plan("a");
    let b = fixture.plan("b");
    let a_store = a.parent.join("known_hosts");
    let b_store = b.parent.join("known_hosts");
    reviewed(&runner, &a);
    let (remote, key) = reviewed(&runner, &b);
    assert_eq!(
        runner.accept_host_key(&remote, &key),
        Ok(Acceptance::Written {
            path: b_store.clone()
        })
    );
    assert_eq!(fs::read_to_string(b_store).unwrap(), LINE);
    assert!(!a_store.exists());
    let (remote, key) = reviewed(&runner, &a);
    assert_eq!(
        runner.accept_host_key(&remote, &key),
        Ok(Acceptance::Written {
            path: a_store.clone()
        })
    );
    assert_eq!(fs::read_to_string(a_store).unwrap(), LINE);
}

#[test]
fn a_new_review_can_finish_while_accept_scans_and_prevents_the_old_write() {
    let fixture = Fixture::new();
    // Leave room for both watchdogs while the stand-in waits for release.
    let runner =
        CloneRunner::new().with_host_keys(SshHostKeys::new().with_timeout(Duration::from_secs(45)));
    let a = fixture.plan("a");
    let b = fixture.plan("b");
    let (remote, key) = reviewed(&runner, &a);
    fs::write(fixture.root.join("gate"), "").unwrap();
    let (sent, received) = mpsc::channel();
    let (replaced, old) = thread::scope(|scope| {
        let accepting = scope.spawn(|| runner.accept_host_key(&remote, &key));
        fixture.wait_for_gated_scan();
        scope.spawn(|| {
            reviewed(&runner, &b);
            sent.send(()).unwrap();
        });
        let replaced = received.recv_timeout(Duration::from_secs(20));
        fs::write(fixture.root.join("release"), "").unwrap();
        (replaced, accepting.join().unwrap())
    });
    assert!(replaced.is_ok(), "a scan held the reviews lock: {old:?}");
    assert_eq!(old, Err(SshError::ReviewStale));
    assert!(!a.parent.join("known_hosts").exists());
    let path = b.parent.join("known_hosts");
    assert_eq!(
        runner.accept_host_key(&remote, &key),
        Ok(Acceptance::Written { path: path.clone() })
    );
    assert_eq!(fs::read_to_string(path).unwrap(), LINE);
}

#[test]
fn concurrent_accepts_of_the_same_review_append_only_once() {
    let fixture = Fixture::new();
    let runner = CloneRunner::new();
    let plan = fixture.plan("dest");
    let (remote, key) = reviewed(&runner, &plan);
    fs::write(fixture.root.join("gate"), "").unwrap();
    let (first, second) = thread::scope(|scope| {
        let accepting = scope.spawn(|| runner.accept_host_key(&remote, &key));
        fixture.wait_for_gated_scan();
        let second = runner.accept_host_key(&remote, &key);
        fs::write(fixture.root.join("release"), "").unwrap();
        (accepting.join().unwrap().unwrap(), second.unwrap())
    });
    let path = plan.parent.join("known_hosts");
    let written = Acceptance::Written { path: path.clone() };
    assert!(
        (first == written && second == Acceptance::AlreadyKnown)
            || (second == written && first == Acceptance::AlreadyKnown)
    );
    assert_eq!(fs::read_to_string(path).unwrap(), LINE);
}

#[test]
fn failed_acceptance_config_probes_report_an_actionable_error_and_keep_the_review() {
    let fixture = Fixture::new();
    let plan = fixture.plan("dest");
    let store = plan.parent.join("known_hosts");
    fs::write(&store, "# existing\n").unwrap();
    let program = fixture.tool("config-git", "exec git \"$@\"");
    let runner = CloneRunner::new().with_program(program.clone());
    let (remote, key) = reviewed(&runner, &plan);
    let mut errors = Vec::new();
    fs::remove_file(&program).unwrap();
    errors.push(runner.accept_host_key(&remote, &key).unwrap_err());
    for script in [
        "exec sleep 10",
        r#"case "$*" in *'--get core.sshCommand') exit 1;; esac; printf 'file:ignored\000malformed\000'"#,
    ] {
        fixture.tool("config-git", script);
        errors.push(runner.accept_host_key(&remote, &key).unwrap_err());
        assert_eq!(fs::read_to_string(&store).unwrap(), "# existing\n");
    }
    assert_eq!(
        fs::read_to_string(fixture.root.join("probe.log"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    for error in errors {
        assert_eq!(error.kind(), "git_ssh_config_unreadable");
        assert_eq!(error.to_string(), "Could not read Git's SSH configuration. Check that Git runs and its configuration files are readable and valid, then accept the host key again.");
    }
    fixture.tool("config-git", "exec git \"$@\"");
    assert_eq!(
        runner.accept_host_key(&remote, &key),
        Ok(Acceptance::Written {
            path: store.clone()
        })
    );
    assert_eq!(
        fs::read_to_string(store).unwrap(),
        format!("# existing\n{LINE}")
    );
}

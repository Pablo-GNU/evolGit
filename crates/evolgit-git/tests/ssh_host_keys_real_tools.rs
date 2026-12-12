//! Host-key detection and acceptance with real OpenSSH tools (T5).
//!
//! These tests never touch the real `~/.ssh`: every case runs against a
//! disposable home directory that holds the `known_hosts` file, and the
//! `known_hosts` paths themselves come from the `ssh -G` output, which a
//! stand-in `ssh` prints with those disposable paths. Real `ssh-keygen`
//! produces the fingerprints, looks entries up and hashes them.
//!
//! The scripts are POSIX shell scripts, so this file is Unix-only: it is Linux
//! evidence, not Windows or WSL proof.
#![cfg(unix)]
// Test helpers sit outside `#[test]` functions, where clippy.toml does not apply.
#![allow(clippy::unwrap_used)]

use evolgit_git::ssh::{
    Acceptance, AcceptedKey, HostKeyReport, HostKeyState, SshError, SshHostKeys, SshKey, SshRemote,
    SshTools,
};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs, process};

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
        let path =
            env::temp_dir().join(format!("evolgit-ssh-{}-{nonce}-{sequence}", process::id()));
        fs::create_dir_all(path.join("home")).unwrap();
        fs::create_dir_all(path.join("bin")).unwrap();
        Self(path)
    }

    fn home(&self) -> PathBuf {
        self.0.join("home")
    }

    fn bin(&self) -> PathBuf {
        self.0.join("bin")
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            assert!(
                std::thread::panicking(),
                "temporary host-key cleanup: {error}"
            );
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
                std::thread::sleep(Duration::from_millis(25));
            }
            Ok(_) => return,
            Err(error) => panic!("run {path:?}: {error}"),
        }
    }
    panic!("{path:?} is still busy for writing after 10 s");
}

/// Writes a stand-in tool that prints `file` and exits with `code`. The bodies
/// of the stand-ins reproduce the output recorded here for OpenSSH 10.2 on
/// Ubuntu; `ssh-keyscan` and `ssh -G` were real, the keys are disposable.
fn printing_tool(dir: &Path, name: &str, file: &Path, code: i32) -> PathBuf {
    let path = dir.join(name);
    write_executable(&path, &format!("cat '{}'\nexit {code}", file.display()));
    path
}

/// A stand-in `ssh` that prints a recorded `-G` output, with the port it was
/// given on the command line, as the real `ssh -G` does with `-p`.
fn fake_ssh(dir: &Path, config: &Path) -> PathBuf {
    let path = dir.join("ssh");
    write_executable(
        &path,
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
    path
}

/// A disposable ed25519 key pair; returns the public line (`type base64`).
fn keypair(dir: &Path, name: &str) -> String {
    keypair_of(dir, name, "ed25519")
}

/// A disposable key pair of `kind`; returns the public line (`type base64`).
fn keypair_of(dir: &Path, name: &str, kind: &str) -> String {
    let output = Command::new("ssh-keygen")
        .args(["-t", kind, "-N", "", "-C", name, "-f"])
        .arg(dir.join(name))
        .output()
        .unwrap_or_else(|error| panic!("run ssh-keygen: {error}"));
    assert!(output.status.success(), "ssh-keygen: {output:?}");
    let public = fs::read_to_string(dir.join(format!("{name}.pub"))).unwrap();
    public
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The SHA-256 fingerprint the real `ssh-keygen` reports for a public line.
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

/// A `known_hosts` line for `name` (the host spec a lookup uses).
fn known_hosts_line(name: &str, public_key: &str) -> String {
    format!("{name} {public_key}\n")
}

/// The `ssh -G` output of an environment with the disposable paths of a test,
/// in the shape OpenSSH 10.2 printed here (`hostname` is the canonical name).
fn ssh_config(
    dir: &Path,
    hostname: &str,
    known_hosts: &Path,
    globals: &str,
    hash: bool,
) -> PathBuf {
    let file = dir.join("ssh-g.txt");
    let text = format!(
        "hostname {hostname}\n\
         canonicalizehostname false\n\
         fingerprinthash SHA256\n\
         hashknownhosts {}\n\
         globalknownhostsfile {globals}\n\
         userknownhostsfile {}\n",
        if hash { "yes" } else { "no" },
        known_hosts.display()
    );
    fs::write(&file, text).unwrap();
    file
}

/// The private directory of the disposable home that holds `known_hosts`.
fn private_dir(dir: &TempDir) -> PathBuf {
    dir.home().join(".ssh")
}

/// The user `known_hosts` of the disposable home.
fn user_known_hosts(dir: &TempDir) -> PathBuf {
    private_dir(dir).join("known_hosts")
}

/// A system `known_hosts` far from the real one.
fn global_known_hosts(dir: &TempDir) -> PathBuf {
    dir.path("system_known_hosts")
}

/// Writes `known_hosts` lines, creating the parent directory.
fn write_known_hosts(path: &Path, lines: &[String]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, lines.concat()).unwrap();
}

/// A stand-in `ssh-keyscan` that prints `<hostspec> <type> <blob>` lines.
fn keyscan(dir: &TempDir, lines: &[String], code: i32) -> PathBuf {
    let file = dir.path("keyscan-output.txt");
    fs::write(&file, lines.concat()).unwrap();
    printing_tool(&dir.bin(), "ssh-keyscan", &file, code)
}

/// A `ssh-keyscan` output line for `hostspec` and a `type base64` public key.
fn presented(hostspec: &str, public_key: &str) -> String {
    format!("{hostspec} {public_key}\n")
}

/// The inspector under test: a stand-in `ssh` for the configuration, a
/// stand-in `ssh-keyscan` for the presented keys and the real `ssh-keygen`,
/// always with a disposable home.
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

fn remote(url: &str) -> SshRemote {
    SshRemote::parse(url).unwrap()
}

// ---------------------------------------------------------------- URLs (T5)

#[test]
fn parses_scp_like_urls_with_and_without_a_user() {
    assert_eq!(
        SshRemote::parse("git@git.example.invalid:owner/repo.git"),
        Ok(SshRemote {
            host: "git.example.invalid".into(),
            port: 22,
            user: Some("git".into()),
        })
    );
    assert_eq!(
        SshRemote::parse("git.example.invalid:owner/repo.git"),
        Ok(SshRemote {
            host: "git.example.invalid".into(),
            port: 22,
            user: None,
        })
    );
    // A colon inside the path does not change the host.
    assert_eq!(
        remote("git.example.invalid:a:b/c").host,
        "git.example.invalid"
    );
}

#[test]
fn a_scp_like_path_may_contain_an_at_sign() {
    // Git splits a scp-like URL at its first `:`, so an `@` before it is the
    // user and an `@` after it belongs to the path: `git clone h:p@th` parses
    // host `h` and path `p@th`.
    assert_eq!(
        SshRemote::parse("git.example.invalid:p@th"),
        Ok(SshRemote {
            host: "git.example.invalid".into(),
            port: 22,
            user: None,
        })
    );
    assert_eq!(
        SshRemote::parse("git@git.example.invalid:p@th"),
        Ok(SshRemote {
            host: "git.example.invalid".into(),
            port: 22,
            user: Some("git".into()),
        })
    );
    // The same holds when the path keeps a `/` after its `@`.
    assert_eq!(
        remote("git.example.invalid:owner/p@th.git").host,
        "git.example.invalid"
    );
    assert_eq!(
        remote("git@git.example.invalid:owner/p@th.git")
            .user
            .as_deref(),
        Some("git")
    );
    assert_eq!(
        remote("git.example.invalid:p@th").known_hosts_name(),
        "git.example.invalid"
    );
}

#[test]
fn refuses_in_the_user_the_characters_the_host_already_refuses() {
    // The user is part of the same argument the host is, so a character the
    // host refuses is refused in the user too (D6). `:` additionally separates
    // the host from the path in a scp-like URL, and a `\\` makes the text a
    // local path before it is parsed at all.
    for user in [
        "gi\"t", "gi't", "gi\\t", "gi[t", "gi]t", "gi,t", "gi;t", "gi|t", "gi%74", "gi$()&t",
    ] {
        let url = format!("ssh://{user}@git.example.invalid/owner/repo.git");
        match SshRemote::parse(&url) {
            Err(SshError::InvalidUrl { reason, .. }) => assert!(
                reason.contains("the user contains an invalid character"),
                "{url}: {reason:?}"
            ),
            other => panic!("{url}: {other:?}"),
        }
    }
    for user in [
        "gi\"t", "gi't", "gi[t", "gi]t", "gi,t", "gi;t", "gi|t", "gi%74", "gi$()&t",
    ] {
        let url = format!("{user}@git.example.invalid:owner/repo.git");
        match SshRemote::parse(&url) {
            Err(SshError::InvalidUrl { reason, .. }) => assert!(
                reason.contains("the user contains an invalid character"),
                "{url}: {reason:?}"
            ),
            other => panic!("{url}: {other:?}"),
        }
    }
}

#[test]
fn parses_ssh_scheme_urls_with_and_without_a_port() {
    let with_port = remote("ssh://git@git.example.invalid:2222/owner/repo.git");
    assert_eq!(with_port.host, "git.example.invalid");
    assert_eq!(with_port.port, 2222);
    assert_eq!(with_port.user.as_deref(), Some("git"));
    let default_port = remote("ssh://git.example.invalid/owner/repo.git");
    assert_eq!(default_port.port, 22);
    assert_eq!(default_port.user, None);
    let explicit = remote("ssh://git.example.invalid:22/owner/repo.git");
    assert_eq!(explicit.port, 22);
}

#[test]
fn parses_bracketed_ipv6_addresses() {
    let remote = remote("ssh://git@[2001:db8::1]:2222/owner/repo.git");
    assert_eq!(remote.host, "2001:db8::1");
    assert_eq!(remote.port, 2222);
}

#[test]
fn rejects_non_ssh_and_local_urls_as_not_applicable() {
    for url in [
        "https://git.example.invalid/owner/repo.git",
        "http://git.example.invalid/owner/repo.git",
        "git://git.example.invalid/owner/repo.git",
        "file:///srv/repo.git",
        "/srv/repo.git",
        "./repo",
        "../repo",
        "~/repo",
        "repo",
        "\\\\server\\share\\repo",
        "C:\\Users\\me\\repo",
        "C:/Users/me/repo",
    ] {
        assert_eq!(
            SshRemote::parse(url),
            Err(SshError::NotApplicable { url: url.into() }),
            "{url}"
        );
    }
}

#[test]
fn rejects_malformed_ssh_urls() {
    for (url, reason) in [
        ("", "the URL is empty"),
        ("ssh://", "the host is empty"),
        ("ssh:///owner/repo.git", "the host is empty"),
        ("ssh://git.example.invalid:/repo.git", "the port is empty"),
        (
            "ssh://git.example.invalid:0/repo.git",
            "the port is out of range",
        ),
        (
            "ssh://git.example.invalid:70000/repo.git",
            "the port is out of range",
        ),
        ("ssh://[2001:db8::1/repo.git", "missing ']'"),
        (
            "ssh://git.example.invalid:22port/repo.git",
            "the port is not a number",
        ),
        ("git@git.example.invalid:", "the path is empty"),
        ("git@:owner/repo.git", "the host is empty"),
        (
            "-oProxyCommand=sh@git.example.invalid:repo.git",
            "the user starts with '-'",
        ),
        (
            "ssh://-oProxyCommand=sh/repo.git",
            "the host starts with '-'",
        ),
        (
            "git @git.example.invalid:repo.git",
            "the user contains whitespace",
        ),
    ] {
        match SshRemote::parse(url) {
            Err(SshError::InvalidUrl {
                url: echoed,
                reason: why,
            }) => {
                assert_eq!(echoed, url, "{url}");
                assert!(
                    why.contains(reason),
                    "{url}: {why:?} does not mention {reason:?}"
                );
            }
            other => panic!("{url}: {other:?}"),
        }
    }
}

#[test]
fn scopes_known_hosts_names_to_the_port() {
    assert_eq!(
        remote("ssh://git.example.invalid/repo.git").known_hosts_name(),
        "git.example.invalid"
    );
    assert_eq!(
        remote("ssh://git.example.invalid:2222/repo.git").known_hosts_name(),
        "[git.example.invalid]:2222"
    );
    assert_eq!(
        remote("ssh://[2001:db8::1]:2222/repo.git").known_hosts_name(),
        "[2001:db8::1]:2222"
    );
}

// ------------------------------------------------------- tool environment

/// The variables the crate's rule removes from every child.
const REMOVED: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_NAMESPACE",
    "GIT_PAGER",
];
/// The variables every tool's own text is pinned with.
const PINNED: [&str; 2] = ["LC_ALL", "LANG"];
/// The value these variables hold in this process while the test runs.
const MARKER: &str = "/should/not/reach/a-tool";

/// Sets those variables in this process and restores them on drop, so a failing
/// assertion does not leave them set for the other tests here.
struct ScrubbedEnv(Vec<(&'static str, Option<std::ffi::OsString>)>);

impl ScrubbedEnv {
    fn set() -> Self {
        let names = REMOVED.into_iter().chain(PINNED);
        let previous: Vec<(&'static str, Option<std::ffi::OsString>)> =
            names.map(|name| (name, env::var_os(name))).collect();
        for (name, _) in &previous {
            env::set_var(name, MARKER);
        }
        Self(previous)
    }
}

impl Drop for ScrubbedEnv {
    fn drop(&mut self) {
        for (name, value) in &self.0 {
            match value {
                Some(value) => env::set_var(name, value),
                None => env::remove_var(name),
            }
        }
    }
}

#[test]
fn the_tools_run_with_a_scrubbed_environment_and_the_home_they_are_given() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(&known_hosts, &[]);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    // A stand-in `ssh-keyscan` that records the environment it was given and
    // then prints the key line.
    let recorded = dir.path("keyscan-output.txt");
    fs::write(&recorded, presented("git.example.invalid", &public)).unwrap();
    let dump = dir.path("env.txt");
    write_executable(
        &dir.bin().join("ssh-keyscan"),
        &format!("env > '{}'\ncat '{}'", dump.display(), recorded.display()),
    );
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = {
        // The variables are set only around the run that must not see them.
        let _scrubbed = ScrubbedEnv::set();
        inspector(&dir)
            .inspect(&remote("git@git.example.invalid:owner/repo.git"))
            .unwrap()
    };

    assert_eq!(report.state, HostKeyState::Unknown);
    let env = fs::read_to_string(&dump).unwrap();
    let lines: Vec<&str> = env.lines().collect();
    // The locale the recorded messages are read in, whatever this process has.
    assert!(lines.contains(&"LC_ALL=C"), "{env}");
    assert!(lines.contains(&"LANG=C"), "{env}");
    // The home the caller gave, not the process home.
    let home = format!("HOME={}", dir.home().display());
    assert!(lines.contains(&home.as_str()), "{env}");
    // Nothing that would redirect Git, and nothing of this process's values.
    for name in REMOVED {
        let assigned = format!("{name}=");
        assert!(
            !lines.iter().any(|line| line.starts_with(&assigned)),
            "{name} reached the tool: {env}"
        );
    }
    assert!(!env.contains(MARKER), "{env}");
}

// ------------------------------------------------------------ detection (T5)

#[test]
fn reports_an_unknown_key_with_the_fingerprint_the_user_will_see() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(&known_hosts, &[]);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(
        &dir,
        &[
            presented("192.0.2.10", &public),
            presented("2001:db8::10", &public),
        ],
        0,
    );
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = inspector(&dir)
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap();

    assert_eq!(report.state, HostKeyState::Unknown);
    assert_eq!(report.host, "git.example.invalid");
    assert_eq!(report.port, 22);
    assert_eq!(report.user.as_deref(), Some("git"));
    assert_eq!(report.user_known_hosts, Some(known_hosts.clone()));
    // One address per family prints the same key twice; the report lists it once.
    assert_eq!(
        report.keys,
        [SshKey {
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: fingerprint(&public),
            public_key: public.clone(),
        }]
    );
    // Detection never writes the trust store.
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), "");
}

#[test]
fn reports_a_known_key_without_writing_anything() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    let before = known_hosts_line("git.example.invalid", &public);
    write_known_hosts(&known_hosts, std::slice::from_ref(&before));
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = inspector(&dir)
        .inspect(&remote("ssh://git@git.example.invalid/owner/repo.git"))
        .unwrap();

    assert_eq!(report.state, HostKeyState::Known);
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), before);
}

#[test]
fn reports_a_changed_key_when_known_hosts_holds_another_key_of_that_type() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "presented");
    let trusted = keypair(&keys, "trusted");
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(
        &known_hosts,
        &[known_hosts_line("git.example.invalid", &trusted)],
    );
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = inspector(&dir)
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap();

    assert_eq!(report.state, HostKeyState::Changed);
    // The key shown is the one the server presents, and it is not trusted.
    assert_eq!(report.keys[0].fingerprint_sha256, fingerprint(&public));
    assert_eq!(report.keys[0].public_key, public);
}

#[test]
fn reports_known_when_any_presented_key_is_already_trusted() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let ed25519 = keypair(&keys, "ed25519");
    let ecdsa = keypair_of(&keys, "ecdsa", "ecdsa");
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(
        &known_hosts,
        &[known_hosts_line("git.example.invalid", &ed25519)],
    );
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(
        &dir,
        &[
            presented("git.example.invalid", &ecdsa),
            presented("git.example.invalid", &ed25519),
        ],
        0,
    );
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = inspector(&dir)
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap();

    assert_eq!(report.state, HostKeyState::Known);
    assert_eq!(report.keys.len(), 2);
}

#[test]
fn a_changed_key_of_another_type_wins_over_a_known_one() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    // The environment trusts this host's ed25519 key, which the server still
    // presents, and it holds an ecdsa key the server no longer presents.
    let ecdsa = keypair_of(&keys, "ecdsa", "ecdsa");
    let ed25519 = keypair_of(&keys, "ed25519", "ed25519");
    let ecdsa_before = keypair_of(&keys, "ecdsa-before", "ecdsa");
    let known_hosts = user_known_hosts(&dir);
    let before = [
        known_hosts_line("git.example.invalid", &ed25519),
        known_hosts_line("git.example.invalid", &ecdsa_before),
    ]
    .concat();
    write_known_hosts(&known_hosts, std::slice::from_ref(&before));
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(
        &dir,
        &[
            presented("git.example.invalid", &ecdsa),
            presented("git.example.invalid", &ed25519),
        ],
        0,
    );
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = inspector(&dir)
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap();

    // One key type differs: a match for another type does not soften that.
    assert_eq!(report.state, HostKeyState::Changed);
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), before);
}

#[test]
fn uses_the_host_and_port_the_environment_resolves() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    // The environment's configuration renames the alias and port 2222 is
    // scoped in known_hosts, as ssh writes it.
    write_known_hosts(
        &known_hosts,
        &[known_hosts_line("[git.example.invalid]:2222", &public)],
    );
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("[git.example.invalid]:2222", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = inspector(&dir)
        .inspect(&remote(
            "ssh://git@alias.example.invalid:2222/owner/repo.git",
        ))
        .unwrap();

    assert_eq!(report.state, HostKeyState::Known);
    assert_eq!(report.host, "git.example.invalid");
    assert_eq!(report.port, 2222);
}

#[test]
fn an_entry_for_another_port_is_not_known() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(
        &known_hosts,
        &[known_hosts_line("[git.example.invalid]:2222", &public)],
    );
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = inspector(&dir)
        .inspect(&remote("ssh://git@git.example.invalid:2200/owner/repo.git"))
        .unwrap();

    assert_eq!(report.state, HostKeyState::Unknown);
}

#[test]
fn reads_the_system_known_hosts_as_well() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(&known_hosts, &[]);
    let globals = global_known_hosts(&dir);
    write_known_hosts(
        &globals,
        &[known_hosts_line("git.example.invalid", &public)],
    );
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &globals.display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = inspector(&dir)
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap();

    assert_eq!(report.state, HostKeyState::Known);
    // An acceptance would still write the user file, never the system one.
    assert_eq!(report.user_known_hosts, Some(known_hosts));
}

#[test]
fn falls_back_to_the_default_user_file_when_ssh_is_missing() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(
        &known_hosts,
        &[known_hosts_line("git.example.invalid", &public)],
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);

    let report = SshHostKeys::new()
        .with_home(dir.home())
        .with_tools(SshTools {
            keyscan: dir.bin().join("ssh-keyscan"),
            keygen: PathBuf::from("ssh-keygen"),
            ssh: dir.bin().join("absent-ssh"),
        })
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap();

    assert_eq!(report.state, HostKeyState::Known);
    assert_eq!(report.user_known_hosts, Some(known_hosts));
}

#[test]
fn expands_a_home_relative_path_from_the_configuration() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    write_known_hosts(
        &user_known_hosts(&dir),
        &[known_hosts_line("git.example.invalid", &public)],
    );
    let config = dir.path("ssh-g.txt");
    fs::write(
        &config,
        "hostname git.example.invalid\nhashknownhosts no\n\
         globalknownhostsfile none\nuserknownhostsfile ~/.ssh/known_hosts\n",
    )
    .unwrap();
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = inspector(&dir)
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap();

    assert_eq!(report.state, HostKeyState::Known);
    assert_eq!(report.user_known_hosts, Some(user_known_hosts(&dir)));
}

#[test]
fn reports_no_user_known_hosts_when_the_environment_names_none() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let config = dir.path("ssh-g.txt");
    fs::write(
        &config,
        "hostname git.example.invalid\nhashknownhosts no\n\
         globalknownhostsfile none\nuserknownhostsfile none\n",
    )
    .unwrap();
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);

    let report = inspector(&dir)
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap();

    assert_eq!(report.state, HostKeyState::Unknown);
    assert_eq!(report.user_known_hosts, None);
}

#[test]
fn fails_when_no_key_is_presented() {
    let dir = TempDir::new();
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(&known_hosts, &[]);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[], 1);
    let _ssh = fake_ssh(&dir.bin(), &config);

    let error = inspector(&dir)
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap_err();

    assert_eq!(error.kind(), "unreachable");
    assert!(matches!(error, SshError::Unreachable { .. }), "{error:?}");
}

#[test]
fn fails_with_a_missing_tool_when_ssh_keyscan_is_not_installed() {
    let dir = TempDir::new();
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(&known_hosts, &[]);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    let _ssh = fake_ssh(&dir.bin(), &config);

    let error = SshHostKeys::new()
        .with_home(dir.home())
        .with_tools(SshTools {
            keyscan: dir.bin().join("absent-ssh-keyscan"),
            keygen: PathBuf::from("ssh-keygen"),
            ssh: dir.bin().join("ssh"),
        })
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap_err();

    assert_eq!(
        error,
        SshError::ToolMissing {
            tool: "ssh-keyscan".into()
        }
    );
    assert_eq!(error.kind(), "tool_missing");
}

#[test]
fn fails_with_a_missing_tool_when_ssh_keygen_is_not_installed() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(&known_hosts, &[]);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);

    let error = SshHostKeys::new()
        .with_home(dir.home())
        .with_tools(SshTools {
            keyscan: dir.bin().join("ssh-keyscan"),
            keygen: dir.bin().join("absent-ssh-keygen"),
            ssh: dir.bin().join("ssh"),
        })
        .inspect(&remote("git@git.example.invalid:owner/repo.git"))
        .unwrap_err();

    // The key cannot be shown without a fingerprint.
    assert_eq!(
        error,
        SshError::ToolMissing {
            tool: "ssh-keygen".into()
        }
    );
}

#[test]
fn fails_with_a_timeout_when_ssh_keyscan_never_answers() {
    let dir = TempDir::new();
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(&known_hosts, &[]);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    let _ssh = fake_ssh(&dir.bin(), &config);
    let scan = dir.bin().join("ssh-keyscan");
    write_executable(&scan, "exec sleep 30");

    let inspector = SshHostKeys::new()
        .with_home(dir.home())
        .with_timeout(Duration::from_millis(200))
        .with_tools(SshTools {
            keyscan: dir.bin().join("ssh-keyscan"),
            keygen: PathBuf::from("ssh-keygen"),
            ssh: dir.bin().join("ssh"),
        });
    let source = remote("git@git.example.invalid:owner/repo.git");
    assert_eq!(
        inspector.inspect(&source).unwrap_err(),
        SshError::Timeout {
            tool: "ssh-keyscan".into(),
            after: Duration::from_millis(200),
        }
    );

    let unchanged = fs::read(&known_hosts).unwrap();
    write_executable(
        &scan,
        "echo 'read (localhost): Connection refused' >&2; exec sleep 30",
    );
    assert_eq!(
        inspector.inspect(&source).unwrap_err(),
        SshError::Unreachable {
            detail: "ssh-keyscan: Connection refused".into()
        }
    );
    assert_eq!(fs::read(&known_hosts).unwrap(), unchanged);
}

#[test]
fn ssh_keyscan_timeout_has_one_collection_budget_for_inherited_pipes() {
    let dir = TempDir::new();
    let known_hosts = user_known_hosts(&dir);
    write_known_hosts(&known_hosts, &[]);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    let ssh = fake_ssh(&dir.bin(), &config);
    let keyscan = dir.bin().join("ssh-keyscan");
    // The parent is killed at 200 ms. The two descendants keep different
    // pipes open; EOF on the first must not restart the collection budget.
    write_executable(&keyscan, "sleep 0.55 2>/dev/null & sleep 1.4 >&2 & wait");
    let timeout = Duration::from_millis(200);
    let inspector = SshHostKeys::new()
        .with_home(dir.home())
        .with_timeout(timeout)
        .with_tools(SshTools {
            keyscan,
            keygen: PathBuf::from("ssh-keygen"),
            ssh,
        });
    let start = std::time::Instant::now();
    let source = remote("git@git.example.invalid:owner/repo.git");
    assert_eq!(
        inspector.inspect(&source).unwrap_err(),
        SshError::Timeout {
            tool: "ssh-keyscan".into(),
            after: timeout,
        }
    );
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_millis(930),
        "scan waited {elapsed:?}"
    );
    assert_eq!(fs::read(&known_hosts).unwrap(), b"");
}

// ----------------------------------------------------------- acceptance (T5)

/// The acceptance call the UI makes after the user confirmed a shown key.
fn accepted(report: &HostKeyReport) -> AcceptedKey {
    let key = &report.keys[0];
    AcceptedKey::new(key.key_type.clone(), key.fingerprint_sha256.clone())
}

#[test]
fn accept_appends_the_key_once_with_safe_permissions() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    let private = private_dir(&dir);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);
    let ssh = inspector(&dir);
    let remote = remote("git@git.example.invalid:owner/repo.git");
    let report = ssh.inspect(&remote).unwrap();
    // Nothing exists until the user accepts.
    assert!(!private.exists());

    assert_eq!(
        ssh.accept(&remote, &accepted(&report)),
        Ok(Acceptance::Written {
            path: known_hosts.clone()
        })
    );
    assert_eq!(
        fs::read_to_string(&known_hosts).unwrap(),
        known_hosts_line("git.example.invalid", &public)
    );
    let directory = fs::metadata(&private).unwrap();
    assert_eq!(directory.permissions().mode() & 0o777, 0o700);
    let file = fs::metadata(&known_hosts).unwrap();
    assert_eq!(file.permissions().mode() & 0o777, 0o600);

    // The clone would find it known now, and accepting again writes nothing.
    assert_eq!(ssh.inspect(&remote).unwrap().state, HostKeyState::Known);
    assert_eq!(
        ssh.accept(&remote, &accepted(&report)),
        Ok(Acceptance::AlreadyKnown)
    );
    assert_eq!(
        fs::read_to_string(&known_hosts).unwrap(),
        known_hosts_line("git.example.invalid", &public)
    );
}

#[test]
fn accept_refuses_a_changed_key_and_writes_nothing() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "presented");
    let trusted = keypair(&keys, "trusted");
    let known_hosts = user_known_hosts(&dir);
    let before = known_hosts_line("git.example.invalid", &trusted);
    write_known_hosts(&known_hosts, std::slice::from_ref(&before));
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);
    let ssh = inspector(&dir);
    let remote = remote("git@git.example.invalid:owner/repo.git");
    let report = ssh.inspect(&remote).unwrap();
    assert_eq!(report.state, HostKeyState::Changed);

    let error = ssh.accept(&remote, &accepted(&report)).unwrap_err();

    assert_eq!(
        error,
        SshError::ChangedKey {
            host: "git.example.invalid".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
        }
    );
    assert_eq!(error.kind(), "host_key_changed");
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), before);
}

#[test]
fn accept_refuses_a_changed_host_even_when_the_accepted_type_is_known() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    // The environment trusts the ed25519 key the server still presents, and an
    // ecdsa key the server no longer presents: the host is changed.
    let ecdsa = keypair_of(&keys, "ecdsa", "ecdsa");
    let ed25519 = keypair_of(&keys, "ed25519", "ed25519");
    let ecdsa_before = keypair_of(&keys, "ecdsa-before", "ecdsa");
    let known_hosts = user_known_hosts(&dir);
    let before = [
        known_hosts_line("git.example.invalid", &ed25519),
        known_hosts_line("git.example.invalid", &ecdsa_before),
    ]
    .concat();
    write_known_hosts(&known_hosts, std::slice::from_ref(&before));
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(
        &dir,
        &[
            presented("git.example.invalid", &ecdsa),
            presented("git.example.invalid", &ed25519),
        ],
        0,
    );
    let _ssh = fake_ssh(&dir.bin(), &config);
    let ssh = inspector(&dir);
    let remote = remote("git@git.example.invalid:owner/repo.git");
    let report = ssh.inspect(&remote).unwrap();
    assert_eq!(report.state, HostKeyState::Changed);
    // The user confirms the ed25519 key, which this environment already trusts.
    let known = report
        .keys
        .iter()
        .find(|key| key.key_type == "ssh-ed25519")
        .unwrap();
    let accepted = AcceptedKey::new(known.key_type.clone(), known.fingerprint_sha256.clone());

    // A changed host is refused exactly as `inspect` classifies it, never
    // reported as already known, and nothing is written.
    let error = ssh.accept(&remote, &accepted).unwrap_err();

    assert_eq!(
        error,
        SshError::ChangedKey {
            host: "git.example.invalid".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
        }
    );
    assert_eq!(error.kind(), "host_key_changed");
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), before);
}

#[test]
fn accept_refuses_a_fingerprint_that_is_no_longer_presented() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let first = keypair(&keys, "first");
    let second = keypair(&keys, "second");
    let known_hosts = user_known_hosts(&dir);
    let private = private_dir(&dir);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &first)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);
    let ssh = inspector(&dir);
    let remote = remote("git@git.example.invalid:owner/repo.git");
    let shown = ssh.inspect(&remote).unwrap();
    // Between the screen and the acceptance the server presents another key.
    keyscan(&dir, &[presented("git.example.invalid", &second)], 0);

    let error = ssh.accept(&remote, &accepted(&shown)).unwrap_err();

    assert_eq!(
        error,
        SshError::FingerprintMismatch {
            accepted: shown.keys[0].fingerprint_sha256.clone(),
            presented: vec![fingerprint(&second)],
        }
    );
    assert_eq!(error.kind(), "fingerprint_mismatch");
    assert!(!private.exists());
}

#[test]
fn accept_keeps_every_existing_line_byte_for_byte() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let other = keypair(&keys, "other");
    let known_hosts = user_known_hosts(&dir);
    let before = [
        known_hosts_line("other.example.invalid", &other),
        "# a comment the user wrote\n".to_owned(),
        known_hosts_line("[scoped.example.invalid]:2222", &other),
    ]
    .concat();
    write_known_hosts(&known_hosts, std::slice::from_ref(&before));
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);
    let ssh = inspector(&dir);
    let remote = remote("git@git.example.invalid:owner/repo.git");

    ssh.accept(&remote, &accepted(&ssh.inspect(&remote).unwrap()))
        .unwrap();

    let after = fs::read_to_string(&known_hosts).unwrap();
    assert_eq!(
        after,
        format!(
            "{before}{}",
            known_hosts_line("git.example.invalid", &public)
        )
    );
}

#[test]
fn accept_starts_a_new_line_after_an_unterminated_one() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let other = keypair(&keys, "other");
    let known_hosts = user_known_hosts(&dir);
    let before = known_hosts_line("other.example.invalid", &other)
        .trim_end()
        .to_owned();
    write_known_hosts(&known_hosts, std::slice::from_ref(&before));
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);
    let ssh = inspector(&dir);
    let remote = remote("git@git.example.invalid:owner/repo.git");

    ssh.accept(&remote, &accepted(&ssh.inspect(&remote).unwrap()))
        .unwrap();

    // The existing entry keeps its bytes and the new one is still a line.
    assert_eq!(
        fs::read_to_string(&known_hosts).unwrap(),
        format!(
            "{before}\n{}",
            known_hosts_line("git.example.invalid", &public)
        )
    );
}

#[test]
fn accept_hashes_the_entry_when_the_environment_asks() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        true,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);
    let ssh = inspector(&dir);
    let remote = remote("git@git.example.invalid:owner/repo.git");

    ssh.accept(&remote, &accepted(&ssh.inspect(&remote).unwrap()))
        .unwrap();

    let written = fs::read_to_string(&known_hosts).unwrap();
    assert!(written.starts_with("|1|"), "{written:?}");
    // The real ssh-keygen resolves the hashed entry the module wrote.
    let found = Command::new("ssh-keygen")
        .args(["-F", "git.example.invalid", "-f"])
        .arg(&known_hosts)
        .output()
        .unwrap();
    assert!(found.status.success(), "{found:?}");
    assert_eq!(ssh.inspect(&remote).unwrap().state, HostKeyState::Known);
}

#[test]
fn accept_writes_a_plain_entry_when_the_environment_does_not_hash() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let known_hosts = user_known_hosts(&dir);
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);
    let ssh = inspector(&dir);
    let remote = remote("git@git.example.invalid:owner/repo.git");

    ssh.accept(&remote, &accepted(&ssh.inspect(&remote).unwrap()))
        .unwrap();

    assert_eq!(
        fs::read_to_string(&known_hosts).unwrap(),
        known_hosts_line("git.example.invalid", &public)
    );
}

#[test]
fn accept_reports_a_permission_failure_and_leaves_the_file_alone() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let other = keypair(&keys, "other");
    let known_hosts = user_known_hosts(&dir);
    let before = known_hosts_line("other.example.invalid", &other);
    write_known_hosts(&known_hosts, std::slice::from_ref(&before));
    fs::set_permissions(&known_hosts, fs::Permissions::from_mode(0o444)).unwrap();
    // A user that ignores file modes (root) cannot be refused by the kernel.
    if fs::OpenOptions::new()
        .append(true)
        .open(&known_hosts)
        .is_ok()
    {
        return;
    }
    let config = ssh_config(
        &dir.path("."),
        "git.example.invalid",
        &known_hosts,
        &global_known_hosts(&dir).display().to_string(),
        false,
    );
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);
    let ssh = inspector(&dir);
    let remote = remote("git@git.example.invalid:owner/repo.git");

    let error = ssh
        .accept(&remote, &accepted(&ssh.inspect(&remote).unwrap()))
        .unwrap_err();

    assert_eq!(error.kind(), "known_hosts_write");
    match &error {
        SshError::KnownHostsWrite { path, kind, .. } => {
            assert_eq!(path, &known_hosts);
            assert_eq!(*kind, std::io::ErrorKind::PermissionDenied);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read_to_string(&known_hosts).unwrap(), before);
}

#[test]
fn accept_refuses_when_the_environment_names_no_user_file() {
    let dir = TempDir::new();
    let keys = dir.path("keys");
    fs::create_dir(&keys).unwrap();
    let public = keypair(&keys, "first");
    let config = dir.path("ssh-g.txt");
    fs::write(
        &config,
        "hostname git.example.invalid\nhashknownhosts no\n\
         globalknownhostsfile none\nuserknownhostsfile none\n",
    )
    .unwrap();
    keyscan(&dir, &[presented("git.example.invalid", &public)], 0);
    let _ssh = fake_ssh(&dir.bin(), &config);
    let ssh = inspector(&dir);
    let remote = remote("git@git.example.invalid:owner/repo.git");

    let error = ssh
        .accept(&remote, &accepted(&ssh.inspect(&remote).unwrap()))
        .unwrap_err();

    assert_eq!(error, SshError::NoKnownHostsFile);
    assert_eq!(error.kind(), "no_known_hosts_file");
    assert!(!private_dir(&dir).exists());
}

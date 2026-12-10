//! Real-Git proof of the commit editor's read side (T3): tip commit, published
//! state, effective identity and signing configuration, on disposable repositories.

// Test helpers sit outside `#[test]` functions, where clippy.toml does not apply.
#![allow(clippy::unwrap_used)]

use evolgit_git::{
    runner::{GitIdentity, GpgFormat, Ident, SigningConfig, TipCommit},
    GitError, GitRunner,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
    sync::Once,
    time::{SystemTime, UNIX_EPOCH},
};

/// Points the runner's own Git at an empty user and system configuration, so
/// the machine running the tests decides nothing. Runs before any Git process.
fn isolate_git_config() {
    static ONCE: Once = Once::new();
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
        let no_home = env::temp_dir().join("evolgit-commit-context-no-home");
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
        let path = env::temp_dir().join(format!("evolgit-cc-{}-{nonce}-{sequence}", process::id()));
        fs::create_dir(&path).unwrap_or_else(|error| panic!("create {path:?}: {error}"));
        Self(path)
    }

    fn repo(&self, name: &str) -> PathBuf {
        let repo = self.0.join(name);
        fs::create_dir(&repo).unwrap_or_else(|error| panic!("create {repo:?}: {error}"));
        git(&repo, &["init", "--template=", "-b", "main"]);
        repo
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

/// Fixture Git: commits get an author through `-c`, which the runner never sees.
fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ])
        .env("LC_ALL", "C")
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("run git {args:?}: {error}"))
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = run(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned()
}

fn tip(repo: &Path) -> TipCommit {
    GitRunner::new()
        .tip_commit(repo)
        .unwrap_or_else(|error| panic!("tip_commit: {error}"))
        .unwrap_or_else(|| panic!("repository has no tip"))
}

/// A bare remote and a clone of it, both on `main`, with one commit pushed.
fn pushed_clone(temp: &TempDir) -> (PathBuf, PathBuf) {
    let remote = temp.0.join("remote.git");
    git(
        &temp.0,
        &["init", "--bare", "--template=", "-b", "main", "remote.git"],
    );
    let repo = temp.repo("local");
    git(&repo, &["commit", "--allow-empty", "-m", "base"]);
    git(&repo, &["remote", "add", "origin", "../remote.git"]);
    git(&repo, &["push", "-u", "origin", "main"]);
    (remote, repo)
}

#[test]
fn tip_commit_reports_sha_subject_and_body() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    git(
        &repo,
        &[
            "commit",
            "--allow-empty",
            "-m",
            "Añade 日本語 first",
            "-m",
            "Body line one\nBody line two",
            "-m",
            "Second paragraph",
        ],
    );
    let tip = tip(&repo);
    assert_eq!(tip.sha, git(&repo, &["rev-parse", "HEAD"]));
    assert_eq!(tip.subject, "Añade 日本語 first");
    assert_eq!(tip.body, "Body line one\nBody line two\n\nSecond paragraph");

    git(&repo, &["commit", "--allow-empty", "-m", "Subject only"]);
    let only = self::tip(&repo);
    assert_eq!(only.subject, "Subject only");
    assert_eq!(only.body, "");
    assert_ne!(only.sha, tip.sha);
}

#[test]
fn unborn_branch_has_no_tip() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    assert_eq!(GitRunner::new().tip_commit(&repo), Ok(None));
}

#[test]
fn tip_without_upstream_is_not_published() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    git(&repo, &["commit", "--allow-empty", "-m", "local only"]);
    assert!(!tip(&repo).published);
}

#[test]
fn tip_published_follows_the_upstream() {
    let temp = TempDir::new();
    let (remote, repo) = pushed_clone(&temp);
    assert!(tip(&repo).published, "upstream equal");

    git(&repo, &["commit", "--allow-empty", "-m", "ahead"]);
    assert!(!tip(&repo).published, "tip ahead of upstream");

    git(&repo, &["push"]);
    assert!(tip(&repo).published, "ahead commit pushed");

    // The upstream moves on while the tip stays: still on the upstream.
    let peer = temp.0.join("peer");
    git(
        &temp.0,
        &[
            "clone",
            "--template=",
            remote.to_str().unwrap_or_default(),
            "peer",
        ],
    );
    git(&peer, &["commit", "--allow-empty", "-m", "peer"]);
    git(&peer, &["push"]);
    git(&repo, &["fetch", "origin"]);
    assert!(tip(&repo).published, "behind only");

    // Amending the pushed tip diverges from the upstream: no longer on it.
    git(
        &repo,
        &["commit", "--amend", "--allow-empty", "-m", "rewritten"],
    );
    assert!(!tip(&repo).published, "diverged");
}

#[test]
fn tip_with_an_upstream_ref_that_is_gone_is_not_published() {
    let temp = TempDir::new();
    let (_remote, repo) = pushed_clone(&temp);
    git(&repo, &["update-ref", "-d", "refs/remotes/origin/main"]);
    assert!(!tip(&repo).published);
}

#[test]
fn detached_head_has_a_tip_and_is_not_published() {
    let temp = TempDir::new();
    let (_remote, repo) = pushed_clone(&temp);
    git(&repo, &["switch", "--detach"]);
    let tip = tip(&repo);
    assert_eq!(tip.subject, "base");
    assert!(!tip.published, "a detached HEAD has no upstream");
}

#[test]
fn identity_is_unset_without_any_configuration() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    assert_eq!(
        GitRunner::new().identity(&repo),
        Ok(GitIdentity {
            name: None,
            email: None
        })
    );
}

#[test]
fn identity_reads_the_effective_configuration() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    git(&repo, &["config", "user.name", "Example User"]);
    let runner = GitRunner::new();
    assert_eq!(
        runner.identity(&repo),
        Ok(GitIdentity {
            name: Some("Example User".into()),
            email: None
        })
    );
    git(&repo, &["config", "user.email", "user@example.invalid"]);
    assert_eq!(
        runner.identity(&repo),
        Ok(GitIdentity {
            name: Some("Example User".into()),
            email: Some("user@example.invalid".into())
        })
    );
    // Git refuses to commit with an empty name, so a blank value counts as unset.
    git(&repo, &["config", "user.name", " "]);
    assert_eq!(runner.identity(&repo).map(|i| i.name), Ok(None));
}

#[test]
fn signing_is_off_and_openpgp_without_configuration() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    assert_eq!(
        GitRunner::new().signing_config(&repo),
        Ok(SigningConfig {
            gpgsign: false,
            format: GpgFormat::OpenPgp,
            has_signing_key: false
        })
    );
}

#[test]
fn signing_reports_the_configuration_but_never_the_key() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    git(&repo, &["config", "commit.gpgsign", "yes"]);
    git(&repo, &["config", "gpg.format", "ssh"]);
    git(
        &repo,
        &["config", "user.signingkey", "/secret/id_ed25519.pub"],
    );
    let config = GitRunner::new()
        .signing_config(&repo)
        .unwrap_or_else(|error| panic!("signing_config: {error}"));
    assert_eq!(
        config,
        SigningConfig {
            gpgsign: true,
            format: GpgFormat::Ssh,
            has_signing_key: true
        }
    );
    assert!(!format!("{config:?}").contains("secret"));

    git(&repo, &["config", "commit.gpgsign", "false"]);
    git(&repo, &["config", "gpg.format", "x509"]);
    git(&repo, &["config", "user.signingkey", ""]);
    assert_eq!(
        GitRunner::new().signing_config(&repo),
        Ok(SigningConfig {
            gpgsign: false,
            format: GpgFormat::X509,
            has_signing_key: false
        })
    );

    git(&repo, &["config", "gpg.format", "future"]);
    assert_eq!(
        GitRunner::new().signing_config(&repo).map(|c| c.format),
        Ok(GpgFormat::Other("future".into()))
    );
}

#[test]
fn an_invalid_boolean_is_a_git_failure_not_a_default() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    git(&repo, &["config", "commit.gpgsign", "maybe"]);
    assert!(matches!(
        GitRunner::new().signing_config(&repo),
        Err(GitError::CommandFailed {
            code: Some(128),
            ..
        })
    ));
}

fn ident(name: &str, email: &str) -> Ident {
    Ident {
        name: name.into(),
        email: email.into(),
    }
}

#[test]
fn effective_identity_is_unknown_when_git_cannot_determine_it() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    let runner = GitRunner::new();
    // Nothing configured: Git is not allowed to guess one from the machine.
    assert_eq!(runner.effective_identity(&repo), Ok(None));
    git(&repo, &["config", "user.name", "Example User"]);
    assert_eq!(runner.effective_identity(&repo), Ok(None));
    // Git refuses a blank name.
    git(&repo, &["config", "user.email", "user@example.invalid"]);
    git(&repo, &["config", "user.name", " "]);
    assert_eq!(runner.effective_identity(&repo), Ok(None));
    // Both the author and the committer must be determinable.
    git(&repo, &["config", "user.name", "Example User"]);
    assert_eq!(
        runner.effective_identity(&repo),
        Ok(Some(ident("Example User", "user@example.invalid")))
    );
}

#[test]
fn effective_identity_is_the_author_git_would_record() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    for (key, value) in [
        ("user.name", "User Name"),
        ("user.email", "user@example.invalid"),
        ("author.name", "Author Name"),
        ("author.email", "author@example.invalid"),
    ] {
        git(&repo, &["config", key, value]);
    }
    assert_eq!(
        GitRunner::new().effective_identity(&repo),
        Ok(Some(ident("Author Name", "author@example.invalid")))
    );
}

#[test]
fn author_and_committer_sections_alone_are_enough() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    let runner = GitRunner::new();
    git(&repo, &["config", "author.name", "Author Name"]);
    git(&repo, &["config", "author.email", "author@example.invalid"]);
    // The committer is still unknown.
    assert_eq!(runner.effective_identity(&repo), Ok(None));
    git(&repo, &["config", "committer.name", "Committer Name"]);
    git(
        &repo,
        &["config", "committer.email", "committer@example.invalid"],
    );
    assert_eq!(
        runner.effective_identity(&repo),
        Ok(Some(ident("Author Name", "author@example.invalid")))
    );
}

#[cfg(unix)]
/// Writes an executable script and returns once the kernel accepts exec'ing it
/// (a fork in another test thread can hold the write fd open: ETXTBSY).
fn write_executable(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;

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

#[cfg(unix)]
#[test]
fn effective_identity_honours_the_identity_environment_variables() {
    let temp = TempDir::new();
    let repo = temp.repo("repo");
    let git_with_environment = temp.0.join("git-with-identity");
    write_executable(
        &git_with_environment,
        "export GIT_AUTHOR_NAME='Env Author' GIT_AUTHOR_EMAIL=env-author@example.invalid\n\
         export GIT_COMMITTER_NAME='Env Committer' GIT_COMMITTER_EMAIL=env-committer@example.invalid\n\
         exec git \"$@\"",
    );
    // Nothing in any configuration file: only the variables.
    assert_eq!(
        GitRunner::new().effective_identity(&repo),
        Ok(None),
        "the plain runner has no variables"
    );
    assert_eq!(
        GitRunner::new()
            .with_program(git_with_environment)
            .effective_identity(&repo),
        Ok(Some(ident("Env Author", "env-author@example.invalid")))
    );
}

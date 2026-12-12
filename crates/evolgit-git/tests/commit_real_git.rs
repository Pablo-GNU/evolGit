//! The commit write path against real Git in disposable repositories (T1).
// Test helpers sit outside `#[test]` functions, where clippy.toml does not apply.
#![allow(clippy::unwrap_used)]

use evolgit_git::{
    CancelToken, CoAuthor, CommitError, CommitMode, CommitOutcome, CommitPlan, CommitRunner,
    CommitStatus, GitError, PlanError,
};
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs};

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
            "evolgit-commit-{}-{nonce}-{sequence}",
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

fn git_bytes(cwd: &Path, args: &[&str]) -> Vec<u8> {
    let output = git_output(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn git_text(cwd: &Path, args: &[&str]) -> String {
    String::from_utf8(git_bytes(cwd, args))
        .unwrap_or_else(|error| panic!("git {args:?} printed non-UTF-8: {error}"))
        .trim_end()
        .to_owned()
}

/// A repository with one commit by the example user. The configuration is local so that
/// the developer's global Git configuration cannot change the outcome.
fn committed_repo(root: &Path) -> PathBuf {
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
    repo
}

fn stage(repo: &Path, name: &str, content: &str) {
    fs::write(repo.join(name), content).unwrap();
    git(repo, &["add", name]);
}

fn plan(message: &str) -> CommitPlan {
    CommitPlan {
        message: message.into(),
        ..CommitPlan::default()
    }
}

fn run(repo: &Path, plan: &CommitPlan) -> CommitOutcome {
    CommitRunner::new()
        .commit(repo, plan, &CancelToken::new(), |_| {})
        .unwrap_or_else(|error| panic!("commit {plan:?}: {error}"))
}

fn head(repo: &Path) -> String {
    git_text(repo, &["rev-parse", "HEAD"])
}

/// The message exactly as stored: everything after the header block.
fn stored_message(repo: &Path) -> String {
    let raw = String::from_utf8(git_bytes(repo, &["cat-file", "commit", "HEAD"])).unwrap();
    let (_, message) = raw.split_once("\n\n").unwrap();
    message.to_owned()
}

fn co_author(name: &str, email: &str) -> CoAuthor {
    CoAuthor {
        name: name.into(),
        email: email.into(),
    }
}

#[test]
fn commits_exactly_the_staged_set() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    stage(&repo, "staged.txt", "staged\n");
    fs::write(repo.join("tracked.txt"), "modified, not staged\n").unwrap();
    fs::write(repo.join("untracked.txt"), "untracked\n").unwrap();
    let before = head(&repo);

    let outcome = run(&repo, &plan("add staged file"));

    assert_eq!(outcome.status, CommitStatus::Committed);
    assert_ne!(head(&repo), before);
    assert_eq!(git_text(&repo, &["rev-parse", "HEAD~1"]), before);
    assert_eq!(
        git_text(&repo, &["show", "--name-only", "--format=", "HEAD"]),
        "staged.txt"
    );
    assert_eq!(
        git_text(&repo, &["status", "--porcelain"]),
        " M tracked.txt\n?? untracked.txt"
    );
    assert_eq!(stored_message(&repo), "add staged file\n");
    assert_eq!(
        git_text(&repo, &["log", "-1", "--format=%an <%ae>"]),
        "Example User <user@example.invalid>"
    );
    // Git's own summary arrives on stdout.
    assert!(String::from_utf8_lossy(&outcome.output.stdout).contains("add staged file"));
}

#[test]
fn the_message_bytes_arrive_on_stdin_unchanged() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    let message = "Añadir ✓ 日本語 — ñandú\n\n# not a comment\n  indented line\n\nbody";
    stage(&repo, "one.txt", "1\n");
    assert_eq!(run(&repo, &plan(message)).status, CommitStatus::Committed);
    // Git adds the final newline and keeps `#` lines, which `-F` does not strip.
    assert_eq!(stored_message(&repo), format!("{message}\n"));
}

#[test]
fn a_message_larger_than_a_pipe_buffer_is_written_concurrently() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    let message = format!(
        "big\n\n{}\n",
        "x".repeat(200) + &"\nline of body text".repeat(20_000)
    );
    stage(&repo, "one.txt", "1\n");
    assert_eq!(run(&repo, &plan(&message)).status, CommitStatus::Committed);
    assert_eq!(stored_message(&repo), message);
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
    stage(&repo, "one.txt", "1\n");
    let outcome = run(&repo, &plan("needs an identity"));
    assert!(
        matches!(outcome.status, CommitStatus::Failed { .. }),
        "{:?}",
        outcome.status
    );
}

#[test]
fn co_authors_and_sign_off_become_trailers() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    stage(&repo, "one.txt", "1\n");
    let plan = CommitPlan {
        message: "subject\n\nbody".into(),
        sign_off: true,
        co_authors: vec![
            co_author("Co-author User", "coauthor@example.invalid"),
            co_author("Other Usér: QA", "othér@example.invalid"),
        ],
        ..CommitPlan::default()
    };
    assert_eq!(run(&repo, &plan).status, CommitStatus::Committed);

    let message = stored_message(&repo);
    assert!(message.starts_with("subject\n\nbody\n\n"), "{message:?}");
    let mut trailers = Command::new("git");
    trailers
        .arg("-C")
        .arg(&repo)
        .args(["log", "-1", "--format=%(trailers:only,unfold)"]);
    let trailers = String::from_utf8(trailers.output().unwrap().stdout).unwrap();
    let mut lines: Vec<_> = trailers.lines().filter(|line| !line.is_empty()).collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "Co-authored-by: Co-author User <coauthor@example.invalid>",
            "Co-authored-by: Other Usér: QA <othér@example.invalid>",
            "Signed-off-by: Example User <user@example.invalid>",
        ]
    );
}

#[test]
fn co_authors_are_trailers_even_when_the_message_starts_with_blank_lines() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    stage(&repo, "one.txt", "1\n");
    let plan = CommitPlan {
        message: "\n\nFix: crash".into(),
        co_authors: vec![co_author("Co-author User", "coauthor@example.invalid")],
        ..CommitPlan::default()
    };
    assert_eq!(run(&repo, &plan).status, CommitStatus::Committed);
    assert_eq!(git_text(&repo, &["log", "-1", "--format=%s"]), "Fix: crash");
    assert_eq!(
        git_text(
            &repo,
            &[
                "log",
                "-1",
                "--format=%(trailers:key=Co-authored-by,valueonly)"
            ]
        ),
        "Co-author User <coauthor@example.invalid>"
    );
}

#[test]
fn co_authors_are_stored_once_whatever_the_trailer_configuration() {
    let example_trailer = "Co-authored-by: Co-author User <coauthor@example.invalid>";
    let other_trailer = "Co-authored-by: Review User <reviewer@example.invalid>";
    let configurations: [&[(&str, &str)]; 4] = [
        &[
            ("trailer.cab.key", "Co-authored-by"),
            ("trailer.cab.ifexists", "doNothing"),
        ],
        &[
            ("trailer.cab.key", "Co-authored-by"),
            ("trailer.cab.ifexists", "replace"),
        ],
        &[("trailer.Co-authored-by.cmd", "echo hijacked")],
        &[
            ("trailer.ifexists", "doNothing"),
            ("trailer.ifmissing", "doNothing"),
            ("trailer.co-authored-by.ifexists", "doNothing"),
        ],
    ];
    for configuration in configurations {
        let temp = TempDir::new();
        let repo = committed_repo(&temp.0);
        for (key, value) in configuration {
            git(&repo, &["config", key, value]);
        }
        stage(&repo, "one.txt", "1\n");
        let plan = CommitPlan {
            sign_off: true,
            co_authors: vec![
                co_author("Co-author User", "coauthor@example.invalid"),
                co_author("Review User", "reviewer@example.invalid"),
            ],
            ..plan("subject\n\nbody")
        };
        assert_eq!(run(&repo, &plan).status, CommitStatus::Committed);
        let message = stored_message(&repo);
        assert_eq!(
            message.matches(example_trailer).count(),
            1,
            "{configuration:?}: {message}"
        );
        assert_eq!(
            message.matches(other_trailer).count(),
            1,
            "{configuration:?}: {message}"
        );
        assert!(
            !message.contains("hijacked"),
            "{configuration:?}: {message}"
        );
        assert!(message.starts_with("subject\n\nbody\n\n"), "{message:?}");
    }
}

#[test]
fn a_reword_needs_a_readable_tip_and_a_runnable_git() {
    let temp = TempDir::new();
    git(&temp.0, &["init", "--template=", "-b", "main", "unborn"]);
    let unborn = temp.0.join("unborn");
    stage(&unborn, "one.txt", "1\n");
    let reword = CommitPlan {
        mode: CommitMode::Reword,
        ..plan("reworded")
    };
    let result = CommitRunner::new().commit(&unborn, &reword, &CancelToken::new(), |_| {});
    assert!(
        matches!(
            result,
            Err(CommitError::Git(GitError::CommandFailed { .. }))
        ),
        "{result:?}"
    );

    let missing = temp.0.join("no-such-git");
    let result = CommitRunner::new().with_program(missing.clone()).commit(
        &unborn,
        &reword,
        &CancelToken::new(),
        |_| {},
    );
    assert_eq!(
        result,
        Err(CommitError::Git(GitError::GitNotFound { program: missing }))
    );
}

#[test]
fn sign_off_and_trailers_are_absent_unless_requested() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    stage(&repo, "one.txt", "1\n");
    assert_eq!(run(&repo, &plan("plain")).status, CommitStatus::Committed);
    assert_eq!(stored_message(&repo), "plain\n");
}

#[test]
fn amend_replaces_the_tip_with_the_staged_set_and_keeps_the_author() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    let base = head(&repo);
    git(&repo, &["config", "user.name", "Other User"]);
    git(&repo, &["config", "user.email", "other@example.invalid"]);
    stage(&repo, "added.txt", "added\n");

    let amend = CommitPlan {
        mode: CommitMode::Amend,
        ..plan("amended")
    };
    assert_eq!(run(&repo, &amend).status, CommitStatus::Committed);

    assert_eq!(git_text(&repo, &["rev-list", "--count", "HEAD"]), "1");
    assert_ne!(head(&repo), base);
    assert_eq!(
        git_text(&repo, &["ls-tree", "-r", "--name-only", "HEAD"]),
        "added.txt\ntracked.txt"
    );
    assert_eq!(stored_message(&repo), "amended\n");
    assert_eq!(
        git_text(&repo, &["log", "-1", "--format=%an <%ae> / %cn <%ce>"]),
        "Example User <user@example.invalid> / Other User <other@example.invalid>"
    );
}

#[test]
fn amend_with_reset_author_takes_the_current_identity() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    git(&repo, &["config", "user.name", "Other User"]);
    git(&repo, &["config", "user.email", "other@example.invalid"]);

    let amend = CommitPlan {
        mode: CommitMode::Amend,
        reset_author: true,
        ..plan("amended")
    };
    assert_eq!(run(&repo, &amend).status, CommitStatus::Committed);
    assert_eq!(
        git_text(&repo, &["log", "-1", "--format=%an <%ae>"]),
        "Other User <other@example.invalid>"
    );
}

#[test]
fn reword_only_changes_the_message_and_leaves_the_staged_set_staged() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    let base_tree = git_text(&repo, &["rev-parse", "HEAD^{tree}"]);
    stage(&repo, "later.txt", "later\n");

    let reword = CommitPlan {
        mode: CommitMode::Reword,
        ..plan("better subject")
    };
    assert_eq!(run(&repo, &reword).status, CommitStatus::Committed);

    assert_eq!(stored_message(&repo), "better subject\n");
    assert_eq!(git_text(&repo, &["rev-parse", "HEAD^{tree}"]), base_tree);
    assert_eq!(git_text(&repo, &["rev-list", "--count", "HEAD"]), "1");
    assert_eq!(
        git_text(&repo, &["diff", "--cached", "--name-only"]),
        "later.txt"
    );
}

#[test]
fn nothing_staged_fails_without_a_commit_unless_empty_is_allowed() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    let before = head(&repo);

    let outcome = run(&repo, &plan("nothing"));
    assert_eq!(outcome.status, CommitStatus::Failed { code: Some(1) });
    assert_eq!(head(&repo), before);

    let empty = CommitPlan {
        allow_empty: true,
        ..plan("empty on purpose")
    };
    assert_eq!(run(&repo, &empty).status, CommitStatus::Committed);
    assert_eq!(git_text(&repo, &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(
        git_text(&repo, &["rev-parse", "HEAD^{tree}"]),
        git_text(&repo, &["rev-parse", "HEAD~1^{tree}"])
    );
}

#[test]
fn an_invalid_plan_is_refused_before_git_runs() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    stage(&repo, "one.txt", "1\n");
    let before = head(&repo);

    let result = CommitRunner::new().commit(&repo, &plan(" \n"), &CancelToken::new(), |_| {});

    assert_eq!(result, Err(CommitError::Plan(PlanError::EmptyMessage)));
    assert_eq!(head(&repo), before);
    assert_eq!(
        git_text(&repo, &["diff", "--cached", "--name-only"]),
        "one.txt"
    );
}

#[test]
fn missing_git_and_empty_directory_are_typed_errors() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    let missing = temp.0.join("no-such-git");
    let result = CommitRunner::new().with_program(missing.clone()).commit(
        &repo,
        &plan("subject"),
        &CancelToken::new(),
        |_| {},
    );
    assert_eq!(
        result,
        Err(CommitError::Git(GitError::GitNotFound { program: missing }))
    );

    let result =
        CommitRunner::new().commit(Path::new(""), &plan("subject"), &CancelToken::new(), |_| {});
    assert!(matches!(
        result,
        Err(CommitError::Git(GitError::Io {
            kind: std::io::ErrorKind::InvalidInput,
            ..
        }))
    ));
}

#[cfg(unix)]
mod unix {
    use super::*;
    use evolgit_git::Signing;
    use std::os::unix::fs::PermissionsExt;

    pub fn hook(repo: &Path, name: &str, body: &str) {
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

    fn hook_log(repo: &Path) -> Vec<String> {
        let log = repo.join(".git").join("hook.log");
        let text = fs::read_to_string(&log).unwrap_or_default();
        let _ = fs::remove_file(log);
        text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn skip_hooks_skips_only_pre_commit_and_commit_msg() {
        let temp = TempDir::new();
        let repo = committed_repo(&temp.0);
        for name in ["pre-commit", "commit-msg"] {
            hook(
                &repo,
                name,
                &format!("echo {name} >> .git/hook.log\nexit 1"),
            );
        }
        for name in ["prepare-commit-msg", "post-commit"] {
            hook(&repo, name, &format!("echo {name} >> .git/hook.log"));
        }
        stage(&repo, "one.txt", "1\n");
        let before = head(&repo);

        let blocked = run(&repo, &plan("hooked"));
        assert_eq!(blocked.status, CommitStatus::Failed { code: Some(1) });
        assert_eq!(head(&repo), before);
        assert_eq!(hook_log(&repo), ["pre-commit"]);

        let skipped = CommitPlan {
            skip_hooks: true,
            ..plan("hooked")
        };
        assert_eq!(run(&repo, &skipped).status, CommitStatus::Committed);
        assert_ne!(head(&repo), before);
        assert_eq!(hook_log(&repo), ["prepare-commit-msg", "post-commit"]);
    }

    #[test]
    fn a_passing_hook_runs_and_the_commit_is_created() {
        let temp = TempDir::new();
        let repo = committed_repo(&temp.0);
        for name in ["pre-commit", "commit-msg", "post-commit"] {
            hook(&repo, name, &format!("echo {name} >> .git/hook.log"));
        }
        stage(&repo, "one.txt", "1\n");
        assert_eq!(run(&repo, &plan("hooked")).status, CommitStatus::Committed);
        assert_eq!(hook_log(&repo), ["pre-commit", "commit-msg", "post-commit"]);
    }

    /// A Git that runs everything, but whose `rev-parse HEAD^{tree}` fails once
    /// a commit has been made through it.
    fn git_failing_the_tree_read_after_a_commit(dir: &Path) -> PathBuf {
        let program = dir.join("git-tree-read-fails");
        let flag = dir.join("committed");
        write_executable(
            &program,
            &format!(
                "case \" $* \" in\n\
                 *\" commit \"*) git \"$@\"; status=$?; touch '{flag}'; exit $status;;\n\
                 *\" rev-parse HEAD^{{tree}} \"*) [ -e '{flag}' ] && {{ echo boom >&2; exit 1; }};;\n\
                 esac\nexec git \"$@\"",
                flag = flag.display()
            ),
        );
        program
    }

    #[test]
    fn a_failed_tree_read_after_a_reword_keeps_the_committed_outcome() {
        let temp = TempDir::new();
        let repo = committed_repo(&temp.0);
        let reword = CommitPlan {
            mode: CommitMode::Reword,
            ..plan("reworded")
        };
        let runner =
            CommitRunner::new().with_program(git_failing_the_tree_read_after_a_commit(&temp.0));
        let outcome = runner
            .commit(&repo, &reword, &CancelToken::new(), |_| {})
            .unwrap();
        assert_eq!(outcome.status, CommitStatus::Committed);
        assert!(outcome.tree_check_failed);
        assert_eq!(git_text(&repo, &["log", "-1", "--format=%s"]), "reworded");

        // A readable tree: the check ran, found the tree unchanged, and says so.
        let again = run(
            &repo,
            &CommitPlan {
                mode: CommitMode::Reword,
                ..plan("again")
            },
        );
        assert_eq!(again.status, CommitStatus::Committed);
        assert!(!again.tree_check_failed);
    }

    #[test]
    fn signing_follows_config_unless_a_flag_overrides_it() {
        let temp = TempDir::new();
        let repo = committed_repo(&temp.0);
        // A signer that always fails stands in for GPG: no key or agent needed.
        git(&repo, &["config", "gpg.program", "false"]);
        git(&repo, &["config", "commit.gpgsign", "false"]);
        stage(&repo, "one.txt", "1\n");
        let before = head(&repo);
        let signing = |signing| CommitPlan {
            signing,
            ..plan("signed?")
        };

        // Config off: `-S` forces signing, which fails.
        let forced = run(&repo, &signing(Signing::Sign));
        assert!(matches!(forced.status, CommitStatus::Failed { .. }));
        assert_eq!(head(&repo), before);

        // Config on: following it fails, `--no-gpg-sign` overrides it.
        git(&repo, &["config", "commit.gpgsign", "true"]);
        let followed = run(&repo, &signing(Signing::FollowConfig));
        assert!(matches!(followed.status, CommitStatus::Failed { .. }));
        assert_eq!(head(&repo), before);
        assert_eq!(
            run(&repo, &signing(Signing::NoSign)).status,
            CommitStatus::Committed
        );
        assert_eq!(git_text(&repo, &["log", "-1", "--format=%G?"]), "N");
    }
}

use evolgit_git::{
    status::{parse_status, ChangeKind},
    worktree::{parse_worktree_list, WorktreeKind},
    GitError, GitRunner, RevParseQuery, MIN_GIT_VERSION,
};
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = env::temp_dir().join(format!("evolgit-t4-{}-{nonce}", process::id()));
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

fn git(cwd: &Path, args: &[&str]) {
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
    let output = command
        .arg("-C")
        .arg(cwd)
        .args([
            "-c",
            "user.name=Runner Test",
            "-c",
            "user.email=runner@example.invalid",
            "-c",
            "core.autocrlf=false",
        ])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_OPTIONAL_LOCKS", "1")
        .env("LC_ALL", "C")
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn committed_repo(root: &Path) -> PathBuf {
    git(root, &["init", "--template=", "-b", "main", "main repo"]);
    let repo = root.join("main repo");
    git(&repo, &["config", "core.autocrlf", "false"]);
    fs::write(repo.join("tracked.txt"), "base\n")
        .unwrap_or_else(|error| panic!("write tracked fixture: {error}"));
    git(&repo, &["add", "tracked.txt"]);
    git(&repo, &["commit", "-m", "base"]);
    repo
}

fn linked_worktree(repo: &Path) -> PathBuf {
    git(repo, &["worktree", "add", "-b", "topic", "../linked repo"]);
    repo.with_file_name("linked repo")
}

#[test]
fn probes_real_git() {
    let runner = GitRunner::new();
    let output = runner.version().unwrap();
    assert!(output.stdout.starts_with(b"git version "));
    let caps = runner.probe().unwrap();
    assert!((caps.version.major, caps.version.minor, caps.version.patch) >= MIN_GIT_VERSION);
    assert_eq!(
        caps.version.raw,
        String::from_utf8(output.stdout).unwrap().trim_end()
    );
    assert!(caps.supports_path_format_absolute && caps.supports_worktree_list_z);
}

#[test]
fn worktree_list_is_accepted_by_the_parser() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    let linked = linked_worktree(&repo);
    let output = GitRunner::new().worktree_list(&repo).unwrap();
    let trees = parse_worktree_list(&output.stdout).unwrap();
    assert_eq!(trees.len(), 2);
    for (tree, kind, expected) in [
        (&trees[0], WorktreeKind::Main, repo),
        (&trees[1], WorktreeKind::Linked, linked),
    ] {
        assert_eq!(tree.kind, kind);
        assert_eq!(
            tree.path.to_path_buf().unwrap().canonicalize().unwrap(),
            expected.canonicalize().unwrap()
        );
    }
}

#[test]
fn status_is_accepted_by_the_parser_in_the_selected_worktree() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    let linked = linked_worktree(&repo);
    fs::write(linked.join("tracked.txt"), "modified\n").unwrap();
    fs::create_dir(linked.join("nested")).unwrap();
    fs::write(linked.join("nested/new file"), "new\n").unwrap();

    let runner = GitRunner::new();
    let main = runner.status(&repo).unwrap();
    assert!(parse_status(&main.stdout).unwrap().entries.is_empty());
    let output = runner.status(&linked).unwrap();
    let report = parse_status(&output.stdout).unwrap();
    assert!(report.branch.oid.is_some());
    let groups = report.groups();
    assert_eq!(groups.unstaged.len(), 1);
    assert_eq!(groups.unstaged[0].kind, ChangeKind::Modified);
    assert_eq!(groups.unstaged[0].path.as_bytes(), b"tracked.txt");
    assert_eq!(groups.untracked.len(), 1);
    assert_eq!(groups.untracked[0].as_bytes(), b"nested/new file");
}

#[test]
fn rev_parse_distinguishes_main_linked_and_bare_repositories() {
    use RevParseQuery::*;

    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    let linked = linked_worktree(&repo);
    git(&temp.0, &["init", "--bare", "--template=", "bare.git"]);
    let bare = temp.0.join("bare.git");

    let runner = GitRunner::new();
    let value = |dir: &Path, query| {
        let output = runner.rev_parse(dir, query).unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        text.trim_end_matches(['\r', '\n']).to_owned()
    };
    let absolute = |dir: &Path, query, expected: &Path| {
        let path = PathBuf::from(value(dir, query));
        assert!(path.is_absolute(), "{path:?}");
        assert_eq!(
            path.canonicalize().unwrap(),
            expected.canonicalize().unwrap()
        );
    };

    for worktree in [&repo, &linked] {
        assert_eq!(value(worktree, IsBareRepository), "false");
        assert_eq!(value(worktree, IsInsideWorkTree), "true");
        absolute(worktree, ShowToplevel, worktree);
        absolute(worktree, GitCommonDir, &repo.join(".git"));
    }
    assert_eq!(value(&bare, IsBareRepository), "true");
    assert_eq!(value(&bare, IsInsideWorkTree), "false");
    absolute(&bare, GitCommonDir, &bare);
    assert!(matches!(
        runner.rev_parse(&bare, ShowToplevel),
        Err(GitError::CommandFailed {
            code: Some(128),
            ..
        })
    ));
}

#[test]
fn classifies_a_non_repository() {
    let temp = TempDir::new();
    assert_eq!(
        GitRunner::new().status(&temp.0),
        Err(GitError::NotARepository {
            dir: temp.0.clone()
        })
    );
}

#[test]
fn non_existing_directory_returns_a_typed_error() {
    let temp = TempDir::new();
    let missing = temp.0.join("missing");
    assert!(matches!(
        GitRunner::new().status(&missing),
        Err(GitError::CommandFailed {
            code: Some(128),
            ..
        })
    ));
}

#[test]
fn empty_directory_is_not_passed_through_to_git() {
    // Git treats -C "" as if no directory had been passed.
    let result = GitRunner::new().status("");
    assert!(matches!(
        result,
        Err(GitError::Io {
            kind: std::io::ErrorKind::InvalidInput,
            ..
        })
    ));
}

#[test]
fn status_does_not_refresh_a_stale_index() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    let index = repo.join(".git/index");
    let tracked = fs::OpenOptions::new()
        .write(true)
        .open(repo.join("tracked.txt"))
        .unwrap();
    // Invalidate the cached stat data without changing the tracked content.
    tracked
        .set_modified(UNIX_EPOCH + Duration::from_secs(86_400))
        .unwrap();
    drop(tracked);
    let bytes = fs::read(&index).unwrap();
    let mtime = fs::metadata(&index).unwrap().modified().unwrap();

    let output = GitRunner::new().status(&repo).unwrap();
    assert!(parse_status(&output.stdout).unwrap().entries.is_empty());
    assert_eq!(fs::read(&index).unwrap(), bytes);
    assert_eq!(fs::metadata(&index).unwrap().modified().unwrap(), mtime);

    // Control: status with optional locks enabled actually refreshes this fixture.
    git(&repo, &["status", "--porcelain=v2"]);
    assert_ne!(
        fs::read(&index).unwrap(),
        bytes,
        "fixture did not have a stale index"
    );
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    fn script(path: &Path, body: &str) -> PathBuf {
        fs::write(path, format!("#!/bin/sh\n{body}\n"))
            .unwrap_or_else(|error| panic!("write {path:?}: {error}"));
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .unwrap_or_else(|error| panic!("make {path:?} executable: {error}"));
        path.to_owned()
    }

    fn fake(temp: &TempDir, body: &str) -> GitRunner {
        GitRunner::new().with_program(script(&temp.0.join("fake git"), body))
    }

    #[test]
    fn status_disables_configured_fsmonitor() {
        let temp = TempDir::new();
        let repo = committed_repo(&temp.0);
        let hook = script(
            &temp.0.join("fsmonitor"),
            r#"printf invoked > "$0.invoked""#,
        );
        let marker = hook.with_extension("invoked");
        git(&repo, &["config", "core.fsmonitor", hook.to_str().unwrap()]);

        GitRunner::new().status(&repo).unwrap();
        assert!(!marker.exists());
        git(&repo, &["status", "--porcelain=v2"]);
        assert!(
            marker.is_file(),
            "fixture did not invoke the configured fsmonitor"
        );
    }

    #[test]
    fn timeout_does_not_wait_for_inherited_pipes() {
        let temp = TempDir::new();
        let timeout = Duration::from_millis(300);
        let runner = fake(&temp, "sleep 5").with_timeout(timeout);
        let start = Instant::now();
        assert_eq!(runner.version(), Err(GitError::Timeout { after: timeout }));
        assert!(start.elapsed() < Duration::from_millis(1500));
    }

    #[test]
    fn timeout_also_applies_after_both_pipes_close() {
        let temp = TempDir::new();
        let timeout = Duration::from_millis(300);
        let runner = fake(&temp, "exec 1>&- 2>&-; exec sleep 5").with_timeout(timeout);
        let start = Instant::now();
        assert_eq!(runner.version(), Err(GitError::Timeout { after: timeout }));
        assert!(start.elapsed() < Duration::from_millis(1500));
    }

    #[test]
    fn enforces_one_output_cap_across_both_streams() {
        let temp = TempDir::new();
        let runner = fake(&temp, "printf 12345; printf 67890 >&2");
        let output = runner.clone().with_max_output(10).version().unwrap();
        assert_eq!(output.stdout, b"12345");
        assert_eq!(output.stderr, b"67890");
        assert_eq!(
            runner.with_max_output(9).version(),
            Err(GitError::OutputTooLarge { limit: 9 })
        );
    }

    #[test]
    fn oversized_output_does_not_wait_for_process_exit() {
        let temp = TempDir::new();
        let runner = fake(&temp, "printf 1234567890; exec sleep 5")
            .with_timeout(Duration::from_secs(2))
            .with_max_output(8);
        let start = Instant::now();
        assert_eq!(runner.version(), Err(GitError::OutputTooLarge { limit: 8 }));
        assert!(start.elapsed() < Duration::from_millis(1500));
    }

    #[test]
    fn drains_stderr_while_stdout_is_still_open() {
        let temp = TempDir::new();
        let output = fake(
            &temp,
            r#"i=0
while [ "$i" -lt 8192 ]; do
    printf 0123456789abcdef >&2
    i=$((i + 1))
done
printf 'done\377'"#,
        )
        .with_timeout(Duration::from_secs(2))
        .version()
        .unwrap();
        assert_eq!(output.stdout, b"done\xff");
        assert_eq!(output.stderr.len(), 128 * 1024);
    }

    #[test]
    fn missing_program_returns_git_not_found() {
        let temp = TempDir::new();
        let program = temp.0.join("does not exist");
        let runner = GitRunner::new().with_program(program.clone());
        assert_eq!(runner.probe(), Err(GitError::GitNotFound { program }));
    }

    #[test]
    fn permission_denied_returns_not_executable() {
        let temp = TempDir::new();
        let program = temp.0.join("not executable");
        fs::write(&program, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o600)).unwrap();
        let runner = GitRunner::new().with_program(program.clone());
        assert_eq!(runner.probe(), Err(GitError::NotExecutable { program }));
    }

    #[test]
    fn rejects_git_without_nul_worktree_lists() {
        let temp = TempDir::new();
        assert!(matches!(
            fake(&temp, "echo 'git version 2.20.0'").probe(),
            Err(GitError::GitTooOld { found, required: MIN_GIT_VERSION })
                if (found.major, found.minor, found.patch) == (2, 20, 0)
        ));
        let minimum = fake(&temp, "echo 'git version 2.36.0'").probe().unwrap();
        assert!(minimum.supports_worktree_list_z && minimum.supports_path_format_absolute);
    }

    #[test]
    fn only_uses_path_format_on_supported_git_versions() {
        let temp = TempDir::new();
        for minor in [30, 31] {
            let runner = fake(
                &temp,
                &format!(
                    r#"for arg do
    case "$arg" in
        --version) echo 'git version 2.{minor}.0'; exit ;;
        rev-parse) shift; printf '%s' "$1"; exit ;;
    esac
    shift
done"#,
                ),
            );
            for (query, option) in [
                (RevParseQuery::ShowToplevel, "--show-toplevel"),
                (RevParseQuery::GitCommonDir, "--git-common-dir"),
            ] {
                let expected = if minor >= 31 {
                    "--path-format=absolute"
                } else {
                    option
                };
                let output = runner.rev_parse(&temp.0, query).unwrap();
                assert_eq!(
                    output.stdout,
                    expected.as_bytes(),
                    "Git 2.{minor}: {query:?}"
                );
            }
        }
    }

    #[test]
    fn classifies_only_exit_128_with_the_c_locale_diagnostic() {
        let temp = TempDir::new();
        let body = "echo 'fatal: detected dubious ownership' >&2;";
        assert_eq!(
            fake(&temp, &format!("{body} exit 128")).status(&temp.0),
            Err(GitError::DubiousOwnership {
                dir: temp.0.clone()
            })
        );
        assert!(matches!(
            fake(&temp, &format!("{body} exit 1")).status(&temp.0),
            Err(GitError::CommandFailed { code: Some(1), .. })
        ));
        assert!(matches!(
            fake(&temp, "echo 'fatal: unsafe repository' >&2; exit 128").status(&temp.0),
            Err(GitError::CommandFailed {
                code: Some(128),
                ..
            })
        ));
    }

    #[test]
    fn nonzero_exit_has_lossy_bounded_stderr() {
        let temp = TempDir::new();
        let Err(GitError::CommandFailed { code, stderr }) = fake(
            &temp,
            r#"i=0
while [ "$i" -lt 8192 ]; do
    printf '\377' >&2
    i=$((i + 1))
done
exit 42"#,
        )
        .version() else {
            panic!("expected CommandFailed");
        };
        assert_eq!(code, Some(42));
        assert!(stderr.starts_with('\u{fffd}'));
        assert!(stderr.len() <= 8 * 1024 && stderr.len() >= 8 * 1024 - 2);
    }
}

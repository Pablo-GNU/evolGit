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
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = env::temp_dir().join(format!("evolgit-t4-{}-{nonce}-{sequence}", process::id()));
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
    let output = git_output(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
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
        .unwrap_or_else(|error| panic!("run git {args:?}: {error}"))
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
    absolute(&repo, GitDir, &repo.join(".git"));
    let linked_git_dir = PathBuf::from(value(&linked, GitDir));
    assert!(linked_git_dir.is_absolute(), "{linked_git_dir:?}");
    assert_eq!(
        linked_git_dir.parent().unwrap().canonicalize().unwrap(),
        repo.join(".git/worktrees").canonicalize().unwrap()
    );
    absolute(&bare, GitDir, &bare);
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
fn deleted_worktree_named_promisor_keeps_the_original_failure() {
    let temp = TempDir::new();
    let repo = committed_repo(&temp.0);
    git(&repo, &["worktree", "add", "-b", "topic", "../promisor-wt"]);
    let linked = repo.with_file_name("promisor-wt");
    fs::remove_dir_all(&linked).unwrap_or_else(|error| panic!("remove worktree: {error}"));
    assert!(matches!(
        GitRunner::new().status(&linked),
        Err(GitError::CommandFailed {
            code: Some(128),
            ..
        })
    ));
}

#[test]
fn status_of_an_unborn_repository_succeeds() {
    let temp = TempDir::new();
    git(&temp.0, &["init", "--template=", "-b", "main", "unborn"]);
    let output = GitRunner::new().status(temp.0.join("unborn")).unwrap();
    assert!(parse_status(&output.stdout).unwrap().entries.is_empty());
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
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::Instant;

    fn script(name: &str, body: &str, mode: u32) -> (TempDir, PathBuf) {
        let temp = TempDir::new();
        let path = temp.0.join(name);
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(mode)
            .open(&path)
            .unwrap_or_else(|error| panic!("create {path:?}: {error}"));
        file.write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
            .unwrap_or_else(|error| panic!("write {path:?}: {error}"));
        file.sync_all()
            .unwrap_or_else(|error| panic!("sync {path:?}: {error}"));
        drop(file);
        (temp, path)
    }

    fn fake(body: &str) -> (TempDir, GitRunner) {
        let (temp, path) = script("fake git", body, 0o755);
        (temp, GitRunner::new().with_program(path))
    }

    fn run_fake<T>(
        runner: &GitRunner,
        run: impl Fn(&GitRunner) -> Result<T, GitError>,
    ) -> Result<T, GitError> {
        const MAX_RETRIES: usize = 20;
        let mut retries = 0;
        loop {
            match run(runner) {
                // A concurrent fork can inherit the fixture's write fd until exec.
                Err(GitError::Io {
                    kind: std::io::ErrorKind::ExecutableFileBusy,
                    message,
                }) => {
                    assert!(
                        retries < MAX_RETRIES,
                        "fake Git executable still busy after {MAX_RETRIES} retries: {message}"
                    );
                    retries += 1;
                    std::thread::sleep(Duration::from_millis(25));
                }
                result => return result,
            }
        }
    }

    // Scheduling-dependent; run with `cargo test -p evolgit-git --offline --test
    // runner_real_git fake_program_fork_stress -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fake_program_fork_stress() {
        const WORKERS: usize = 8;
        const TRIALS: usize = 200;
        let start = std::sync::Barrier::new(WORKERS + 4);
        let failures: usize = std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    start.wait();
                    for _ in 0..1000 {
                        assert!(Command::new("true").status().unwrap().success());
                    }
                });
            }
            let workers: Vec<_> = (0..WORKERS)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        (0..TRIALS)
                            .filter(|_| {
                                let (_temp, runner) = fake("printf ok");
                                match run_fake(&runner, GitRunner::version) {
                                    Ok(output) => {
                                        assert_eq!(output.stdout, b"ok");
                                        false
                                    }
                                    Err(GitError::Io {
                                        kind: std::io::ErrorKind::ExecutableFileBusy,
                                        ..
                                    }) => true,
                                    Err(error) => {
                                        panic!("unexpected fake program error: {error:?}")
                                    }
                                }
                            })
                            .count()
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().unwrap())
                .sum()
        });
        eprintln!("ETXTBSY: {failures}/{} fake program runs", WORKERS * TRIALS);
        assert_eq!(failures, 0);
    }

    #[test]
    fn status_disables_configured_fsmonitor() {
        let temp = TempDir::new();
        let repo = committed_repo(&temp.0);
        let (_hook_temp, hook) = script("fsmonitor", r#"printf invoked > "$0.invoked""#, 0o755);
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

    /// Makes status rehash `name` by invalidating its cached stat data.
    fn make_index_stale(repo: &Path, name: &str) {
        fs::File::options()
            .write(true)
            .open(repo.join(name))
            .and_then(|file| file.set_modified(UNIX_EPOCH + Duration::from_secs(86_400)))
            .unwrap_or_else(|error| panic!("invalidate {name} stat data: {error}"));
    }

    #[test]
    fn failing_clean_filter_on_a_file_named_like_a_missing_object_is_not_missing_objects() {
        let temp = TempDir::new();
        let repo = committed_repo(&temp.0);
        fs::write(repo.join(".gitattributes"), "*.bin filter=req\n").unwrap();
        fs::write(repo.join("bad object promisor.bin"), "data\n").unwrap();
        git(&repo, &["config", "filter.req.clean", "cat"]);
        git(&repo, &["config", "filter.req.required", "true"]);
        git(&repo, &["add", ".gitattributes", "bad object promisor.bin"]);
        git(&repo, &["commit", "-m", "filtered"]);
        git(&repo, &["config", "filter.req.clean", "false"]);
        make_index_stale(&repo, "bad object promisor.bin");

        let plain = git_output(&repo, &["status", "--porcelain=v2"]);
        assert!(!plain.status.success(), "fixture did not make status fail");
        let Err(GitError::CommandFailed { code, stderr }) = GitRunner::new().status(&repo) else {
            panic!("expected the original CommandFailed");
        };
        assert_eq!(code, plain.status.code());
        assert!(stderr.contains("bad object promisor.bin"), "{stderr}");
    }

    #[test]
    fn status_runs_the_configured_clean_filter_like_git() {
        let temp = TempDir::new();
        let repo = committed_repo(&temp.0);
        fs::write(repo.join(".gitattributes"), "tracked.txt filter=rw\n").unwrap();
        git(&repo, &["config", "filter.rw.clean", "sed s/a/b/"]);
        git(&repo, &["add", ".gitattributes"]);
        git(&repo, &["add", "--renormalize", "tracked.txt"]);
        git(&repo, &["commit", "-m", "through the filter"]);
        make_index_stale(&repo, "tracked.txt");

        // The worktree holds `base`, the commit holds the filtered `bbse`: only
        // running the filter shows the file as unchanged.
        let output = GitRunner::new().status(&repo).unwrap();
        assert!(parse_status(&output.stdout).unwrap().entries.is_empty());
        let plain = git_output(&repo, &["status", "--porcelain=v2"]);
        assert!(plain.status.success());
        assert!(!String::from_utf8_lossy(&plain.stdout).contains(" .M "));
    }

    #[test]
    fn status_passes_the_submodule_and_untracked_options() {
        let (_temp, runner) = fake(
            r#"for arg do
    case "$arg" in
        status) printf '%s|' "$*"; exit ;;
    esac
    shift
done"#,
        );
        let output = run_fake(&runner, |r| r.status(".")).unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.ends_with("status --porcelain=v2 -z --branch --untracked-files=all|"));
    }

    fn object_files(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).unwrap_or_else(|error| panic!("read {dir:?}: {error}")) {
            let path = entry.unwrap_or_else(|e| panic!("entry: {e}")).path();
            if path.is_dir() {
                found.extend(object_files(&path));
            } else {
                found.push(path);
            }
        }
        found.sort();
        found
    }

    #[test]
    fn status_does_not_lazy_fetch_into_a_partial_clone() {
        // `GIT_NO_LAZY_FETCH` exists from Git 2.44; older Git would fetch.
        let version = GitRunner::new().probe().unwrap().version;
        if (version.major, version.minor) < (2, 44) {
            eprintln!("skipped: {} predates GIT_NO_LAZY_FETCH", version.raw);
            return;
        }
        let temp = TempDir::new();
        let repo = committed_repo(&temp.0);
        git(&repo, &["config", "uploadpack.allowFilter", "true"]);
        let url = format!("file://{}", repo.display());
        git(
            &temp.0,
            &["clone", "--no-checkout", "--filter=tree:0", &url, "partial"],
        );
        let partial = temp.0.join("partial");
        let objects = object_files(&partial.join(".git/objects"));

        assert!(matches!(
            GitRunner::new().status(&partial),
            Err(GitError::MissingObjects { .. })
        ));
        assert_eq!(object_files(&partial.join(".git/objects")), objects);
        // Control: plain status fetches the missing HEAD tree.
        git(&partial, &["status", "--porcelain=v2"]);
        assert_ne!(object_files(&partial.join(".git/objects")), objects);
    }

    #[test]
    fn timeout_does_not_wait_for_inherited_pipes() {
        let timeout = Duration::from_millis(300);
        let (temp, runner) = fake(r#"echo $$ > "$0.pid"; sleep 5"#);
        let runner = runner.with_timeout(timeout);
        let start = Instant::now();
        assert_eq!(
            run_fake(&runner, GitRunner::version),
            Err(GitError::Timeout { after: timeout })
        );
        assert!(start.elapsed() < Duration::from_millis(1500));

        // The killed child is reaped soon afterwards (/proc entries vanish only once reaped).
        let pid = fs::read_to_string(temp.0.join("fake git.pid")).unwrap();
        let entry = Path::new("/proc").join(pid.trim());
        let deadline = Instant::now() + Duration::from_secs(3);
        while entry.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!entry.exists(), "child {pid} was not reaped");
    }

    #[test]
    fn timeout_also_applies_after_both_pipes_close() {
        let timeout = Duration::from_millis(300);
        let (_temp, runner) = fake("exec 1>&- 2>&-; exec sleep 5");
        let runner = runner.with_timeout(timeout);
        let start = Instant::now();
        assert_eq!(
            run_fake(&runner, GitRunner::version),
            Err(GitError::Timeout { after: timeout })
        );
        assert!(start.elapsed() < Duration::from_millis(1500));
    }

    #[test]
    fn enforces_one_output_cap_across_both_streams() {
        let (_temp, runner) = fake("printf 12345; printf 67890 >&2");
        let output = run_fake(&runner.clone().with_max_output(10), GitRunner::version).unwrap();
        assert_eq!(output.stdout, b"12345");
        assert_eq!(output.stderr, b"67890");
        assert_eq!(
            run_fake(&runner.with_max_output(9), GitRunner::version),
            Err(GitError::OutputTooLarge { limit: 9 })
        );
    }

    #[test]
    fn oversized_output_does_not_wait_for_process_exit() {
        let (_temp, runner) = fake("printf 1234567890; exec sleep 5");
        let runner = runner
            .with_timeout(Duration::from_secs(2))
            .with_max_output(8);
        let start = Instant::now();
        assert_eq!(
            run_fake(&runner, GitRunner::version),
            Err(GitError::OutputTooLarge { limit: 8 })
        );
        assert!(start.elapsed() < Duration::from_millis(1500));
    }

    #[test]
    fn drains_stderr_while_stdout_is_still_open() {
        let (_temp, runner) = fake(
            r#"i=0
while [ "$i" -lt 8192 ]; do
    printf 0123456789abcdef >&2
    i=$((i + 1))
done
printf 'done\377'"#,
        );
        let runner = runner.with_timeout(Duration::from_secs(2));
        let output = run_fake(&runner, GitRunner::version).unwrap();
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
        let (_temp, program) = script("not executable", "", 0o600);
        let runner = GitRunner::new().with_program(program.clone());
        assert_eq!(
            run_fake(&runner, GitRunner::probe),
            Err(GitError::NotExecutable { program })
        );
    }

    #[test]
    fn rejects_git_without_nul_worktree_lists() {
        let (_old_temp, old_runner) = fake("echo 'git version 2.20.0'");
        assert!(matches!(
            run_fake(&old_runner, GitRunner::probe),
            Err(GitError::GitTooOld { found, required: MIN_GIT_VERSION })
                if (found.major, found.minor, found.patch) == (2, 20, 0)
        ));
        let (_minimum_temp, minimum_runner) = fake("echo 'git version 2.36.0'");
        let minimum = run_fake(&minimum_runner, GitRunner::probe).unwrap();
        assert!(minimum.supports_worktree_list_z && minimum.supports_path_format_absolute);
    }

    #[test]
    fn only_uses_path_format_on_supported_git_versions() {
        let temp = TempDir::new();
        for minor in [30, 31] {
            let (_program_temp, runner) = fake(&format!(
                r#"for arg do
    case "$arg" in
        --version) echo 'git version 2.{minor}.0'; exit ;;
        rev-parse) shift; printf '%s' "$1"; exit ;;
    esac
    shift
done"#,
            ));
            for (query, option) in [
                (RevParseQuery::ShowToplevel, "--show-toplevel"),
                (RevParseQuery::GitCommonDir, "--git-common-dir"),
                (RevParseQuery::GitDir, "--absolute-git-dir"),
            ] {
                let expected = if minor >= 31 {
                    "--path-format=absolute"
                } else {
                    option
                };
                let output = run_fake(&runner, |r| r.rev_parse(&temp.0, query)).unwrap();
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
        let status = |r: &GitRunner| r.status(&temp.0);
        let (_dubious_temp, dubious_runner) = fake(&format!("{body} exit 128"));
        assert_eq!(
            run_fake(&dubious_runner, status),
            Err(GitError::DubiousOwnership {
                dir: temp.0.clone()
            })
        );
        let (_exit_one_temp, exit_one_runner) = fake(&format!("{body} exit 1"));
        assert!(matches!(
            run_fake(&exit_one_runner, status),
            Err(GitError::CommandFailed { code: Some(1), .. })
        ));
        let (_unsafe_temp, unsafe_runner) = fake("echo 'fatal: unsafe repository' >&2; exit 128");
        assert!(matches!(
            run_fake(&unsafe_runner, status),
            Err(GitError::CommandFailed {
                code: Some(128),
                ..
            })
        ));
    }

    /// A fake Git whose `status` and `worktree list` fail with `message` and
    /// whose follow-up probe answers `rev-parse` with `rev_parse` and
    /// `cat-file` with `cat_file` (shell commands).
    fn failing_with_probe(message: &str, rev_parse: &str, cat_file: &str) -> (TempDir, GitRunner) {
        fake(&format!(
            r#"for arg do
    case "$arg" in
        --version) echo 'git version 2.44.0' ;;
        status|worktree) echo '{message}' >&2; exit 128 ;;
        rev-parse) {rev_parse} ;;
        cat-file) {cat_file} ;;
    esac
done"#
        ))
    }

    #[test]
    fn maps_missing_objects_only_when_head_resolves_but_its_tree_is_absent() {
        let message = "error: some diagnostic";
        let (_temp, runner) = failing_with_probe(message, "exit 0", "exit 1");
        for result in [
            run_fake(&runner, |r| r.worktree_list(".")),
            run_fake(&runner, |r| r.status(".")),
        ] {
            assert!(matches!(
                result,
                Err(GitError::MissingObjects { stderr }) if stderr.contains(message)
            ));
        }
    }

    #[test]
    fn keeps_the_original_failure_unless_the_probe_proves_the_tree_is_missing() {
        let message = "error: bad tree object HEAD";
        for (name, rev_parse, cat_file) in [
            ("tree present", "exit 0", "exit 0"),
            ("unborn HEAD", "exit 1", "exit 1"),
            ("probe error", "exit 128", "exit 128"),
            ("probe killed by a signal", "exit 0", "kill -KILL $$"),
        ] {
            let (_temp, runner) = failing_with_probe(message, rev_parse, cat_file);
            for result in [
                run_fake(&runner, |r| r.worktree_list(".")),
                run_fake(&runner, |r| r.status(".")),
            ] {
                assert!(
                    matches!(
                        &result,
                        Err(GitError::CommandFailed { code: Some(128), stderr })
                            if stderr.contains(message)
                    ),
                    "{name}: {result:?}"
                );
            }
        }
    }

    #[test]
    fn does_not_probe_on_git_without_no_lazy_fetch() {
        let (temp, runner) = fake(
            r#"echo "$*" >> "$0.log"
for arg do
    case "$arg" in
        --version) echo 'git version 2.43.0'; exit 0 ;;
        status) echo 'error: x' >&2; exit 128 ;;
    esac
done"#,
        );
        assert!(matches!(
            run_fake(&runner, |r| r.status(".")),
            Err(GitError::CommandFailed {
                code: Some(128),
                ..
            })
        ));
        let log = fs::read_to_string(temp.0.join("fake git.log")).unwrap();
        assert_eq!(log.lines().count(), 2, "only status and --version: {log}");
    }

    #[test]
    fn probe_shares_the_timeout_of_the_original_call() {
        let (_temp, runner) = failing_with_probe("error: x", "exit 0", "sleep 5");
        let runner = runner.with_timeout(Duration::from_millis(600));
        let start = Instant::now();
        assert!(matches!(
            run_fake(&runner, |r| r.status(".")),
            Err(GitError::CommandFailed {
                code: Some(128),
                ..
            })
        ));
        assert!(start.elapsed() < Duration::from_millis(1500));
    }

    /// True when `/proc/<pid>` is gone or the process is not a zombie. Passes
    /// trivially on systems without /proc, where nothing can be observed.
    fn is_not_zombie(pid: &str) -> bool {
        match fs::read_to_string(Path::new("/proc").join(pid).join("stat")) {
            // `pid (comm) S ...`: the state follows the last closing parenthesis.
            Ok(stat) => stat
                .rsplit_once(") ")
                .is_none_or(|(_, rest)| !rest.starts_with('Z')),
            Err(_) => true,
        }
    }

    #[test]
    fn many_timed_out_children_are_all_reaped_without_blocking_callers() {
        const CHILDREN: usize = 40;
        /// How far past its timeout a caller may be kept waiting.
        const SLACK: Duration = Duration::from_millis(1400);
        // Each result: the child's pid, how long the caller waited, its timeout.
        let results: Vec<(String, Duration, Duration)> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..CHILDREN)
                .map(|_| {
                    scope.spawn(|| {
                        // Under load the timeout can kill the shell before its first
                        // command, so there is no pid to check: that attempt is repeated
                        // with a longer timeout (100 ms up to 6.4 s), and a pid is still
                        // needed from each worker. The fake outlives the longest timeout.
                        let mut timeout = Duration::from_millis(100);
                        loop {
                            let (temp, runner) = fake(r#"echo $$ > "$0.pid"; sleep 10"#);
                            let runner = runner.with_timeout(timeout);
                            let start = Instant::now();
                            assert_eq!(
                                run_fake(&runner, GitRunner::version),
                                Err(GitError::Timeout { after: timeout })
                            );
                            let elapsed = start.elapsed();
                            if let Ok(pid) = fs::read_to_string(temp.0.join("fake git.pid")) {
                                return (pid.trim().to_owned(), elapsed, timeout);
                            }
                            assert!(
                                timeout < Duration::from_secs(5),
                                "the fake never started within {timeout:?}"
                            );
                            timeout *= 4;
                        }
                    })
                })
                .collect();
            workers.into_iter().map(|w| w.join().unwrap()).collect()
        });
        for (pid, elapsed, timeout) in &results {
            assert!(*elapsed < *timeout + SLACK, "{pid}: {elapsed:?}");
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut zombies: Vec<&str>;
        loop {
            zombies = results
                .iter()
                .map(|(pid, ..)| pid.as_str())
                .filter(|pid| !is_not_zombie(pid))
                .collect();
            if zombies.is_empty() || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(zombies.is_empty(), "unreaped children: {zombies:?}");
    }

    #[test]
    fn nonzero_exit_has_lossy_bounded_stderr() {
        let (_temp, runner) = fake(
            r#"i=0
while [ "$i" -lt 8192 ]; do
    printf '\377' >&2
    i=$((i + 1))
done
exit 42"#,
        );
        let Err(GitError::CommandFailed { code, stderr }) = run_fake(&runner, GitRunner::version)
        else {
            panic!("expected CommandFailed");
        };
        assert_eq!(code, Some(42));
        assert!(stderr.starts_with('\u{fffd}'));
        assert!(stderr.len() <= 8 * 1024 && stderr.len() >= 8 * 1024 - 2);
    }
}

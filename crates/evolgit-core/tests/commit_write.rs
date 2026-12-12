//! Preview and guarded commit against real Git in disposable repositories.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{git, linked, write_executable, TempDir};
use evolgit_core::{CommitEvent, CommitResult, CoreError, Repository, RepositoryService};
use evolgit_git::{
    path::GitPath, CancelToken, CoAuthor, CommitMode, CommitPlan, GitCapabilities, GitRunner,
    GitVersion, PlanError, Signing,
};
use std::{
    env,
    ffi::OsString,
    fs,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::Once,
    thread,
    time::Duration,
};

/// The service and the spawned Git must not see the developer's configuration.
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
        let no_home = env::temp_dir().join("evolgit-core-commit-write-no-home");
        env::set_var("HOME", &no_home);
        env::set_var("XDG_CONFIG_HOME", no_home.join("xdg"));
        env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
    });
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn plan(message: &str) -> CommitPlan {
    CommitPlan {
        message: message.into(),
        ..CommitPlan::default()
    }
}

struct Fixture {
    _temp: TempDir,
    repo: PathBuf,
    argv_log: PathBuf,
    service: RepositoryService,
    root: GitPath,
    repository: Repository,
}

impl Fixture {
    /// A repository with one commit and an identity; Git is reached through a
    /// wrapper that records the argv of the `commit` invocation.
    fn new() -> Self {
        Self::build(true, true)
    }

    fn build(commit: bool, identity: bool) -> Self {
        isolate_git_config();
        let temp = TempDir::new();
        let repo = if commit {
            temp.committed_repo()
        } else {
            git(
                temp.path(),
                &["init", "--template=", "-b", "main", "main repo"],
            );
            temp.path().join("main repo")
        };
        if identity {
            git(&repo, &["config", "user.name", "Example User"]);
            git(&repo, &["config", "user.email", "user@example.invalid"]);
        }
        let argv_log = temp.path().join("commit-argv");
        let wrapper = temp.path().join("git-wrapper");
        write_executable(
            &wrapper,
            &format!(
                "case \" $* \" in *\" commit \"*) printf '%s\\0' \"$@\" > '{log}';; *\" status \"*) [ -e '{log}' ] && [ -e '{log}.fail-status' ] && exit 1;; *\" rev-parse HEAD^{{tree}} \"*) [ -e '{log}' ] && [ -e '{log}.fail-tree' ] && exit 1;; esac\nexec git \"$@\"",
                log = argv_log.display()
            ),
        );
        let service = RepositoryService::with_runner(GitRunner::new().with_program(wrapper));
        let repository = service.open_repository(text(&repo)).unwrap();
        let root = repository.root.clone();
        Self {
            _temp: temp,
            repo,
            argv_log,
            service,
            root,
            repository,
        }
    }

    fn write(&self, name: &str, content: &str) {
        fs::write(self.repo.join(name), content).unwrap();
    }

    fn stage(&self, name: &str, content: &str) {
        self.write(name, content);
        git(&self.repo, &["add", name]);
    }

    fn head(&self) -> String {
        String::from_utf8(git(&self.repo, &["rev-parse", "HEAD"]))
            .unwrap()
            .trim()
            .into()
    }

    fn commit(
        &self,
        plan: &CommitPlan,
        snapshot: &evolgit_core::WriteSnapshot,
    ) -> Result<evolgit_core::CommitReport, CoreError> {
        self.service.commit(
            &self.repository,
            &self.root,
            plan,
            snapshot,
            &CancelToken::new(),
            |_| {},
        )
    }

    fn snapshot(&self) -> evolgit_core::WriteSnapshot {
        self.service
            .commit_context(&self.repository, &self.root)
            .unwrap()
            .snapshot
    }

    fn lock(&self) -> PathBuf {
        PathBuf::from(
            String::from_utf8(git(&self.repo, &["rev-parse", "--absolute-git-dir"]))
                .unwrap()
                .trim(),
        )
        .join("index.lock")
    }

    /// A file next to the fixture's other scratch files, for hooks to signal through.
    fn marker(&self, name: &str) -> PathBuf {
        self.argv_log.with_file_name(name)
    }

    fn logged_argv(&self) -> Vec<OsString> {
        let bytes = fs::read(&self.argv_log).unwrap();
        bytes
            .strip_suffix(&[0])
            .unwrap()
            .split(|&byte| byte == 0)
            .map(|part| OsString::from_vec(part.to_vec()))
            .collect()
    }
}

fn co_author(name: &str, email: &str) -> CoAuthor {
    CoAuthor {
        name: name.into(),
        email: email.into(),
    }
}

fn every_variant() -> Vec<CommitPlan> {
    let base = plan("subject\n\nbody with spaces and 'quotes' and ñandú");
    let with = |change: fn(&mut CommitPlan)| {
        let mut variant = base.clone();
        change(&mut variant);
        variant
    };
    vec![
        base.clone(),
        with(|p| p.mode = CommitMode::Amend),
        with(|p| p.mode = CommitMode::Reword),
        with(|p| {
            p.mode = CommitMode::Amend;
            p.reset_author = true;
        }),
        with(|p| {
            p.mode = CommitMode::Reword;
            p.reset_author = true;
        }),
        with(|p| p.skip_hooks = true),
        with(|p| p.sign_off = true),
        with(|p| p.signing = Signing::Sign),
        with(|p| p.signing = Signing::NoSign),
        with(|p| p.allow_empty = true),
        with(|p| p.co_authors = vec![co_author("Example Usér's Alias", "user@example.invalid")]),
        with(|p| {
            p.co_authors = vec![
                co_author("Example Usér", "user@example.invalid"),
                co_author("日本語", "other@example.invalid"),
            ]
        }),
        with(|p| {
            p.mode = CommitMode::Amend;
            p.reset_author = true;
            p.skip_hooks = true;
            p.sign_off = true;
            p.signing = Signing::NoSign;
            p.allow_empty = true;
            p.co_authors = vec![co_author("Example Usér", "user@example.invalid")];
        }),
    ]
}

#[test]
fn the_preview_is_the_executed_argv_for_every_plan_variant() {
    let fixture = Fixture::new();
    for (index, variant) in every_variant().iter().enumerate() {
        fixture.stage(&format!("file {index}.txt"), "content\n");
        let snapshot = fixture.snapshot();
        let preview = fixture
            .service
            .commit_preview(&fixture.repository, &fixture.root, variant)
            .unwrap();
        let _ = fs::remove_file(&fixture.argv_log);
        // Signing may fail without a key; the argv is recorded before Git runs.
        fixture.commit(variant, &snapshot).unwrap();
        assert_eq!(preview.argv, fixture.logged_argv(), "variant {index}");
        assert_eq!(Some(preview.message), variant.final_message().ok());
        assert!(preview.command.starts_with("git "));
    }
}

#[test]
fn the_preview_shows_the_final_message_with_co_authors_and_no_trailer_arguments() {
    let fixture = Fixture::new();
    let mut with_authors = plan("secret subject\n\nsecret body");
    with_authors.co_authors = vec![co_author("Example Usér", "user@example.invalid")];
    let preview = fixture
        .service
        .commit_preview(&fixture.repository, &fixture.root, &with_authors)
        .unwrap();
    assert_eq!(
        preview.message,
        "secret subject\n\nsecret body\n\nCo-authored-by: Example Usér <user@example.invalid>\n"
    );
    assert_eq!(
        Some(preview.message.clone()),
        with_authors.final_message().ok()
    );
    // The shown message is the one Git records.
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    fixture.commit(&with_authors, &snapshot).unwrap();
    let recorded = git(&fixture.repo, &["log", "-1", "--format=%B"]);
    assert_eq!(
        String::from_utf8(recorded).unwrap().trim_end(),
        preview.message.trim_end()
    );
    assert!(preview.command.ends_with(" commit -F -"));
    assert!(!preview.command.contains("trailer"));
    assert!(!preview.command.contains("secret"));
    assert!(preview
        .argv
        .iter()
        .all(|arg| !arg.to_string_lossy().contains("secret")));
}

#[test]
fn the_preview_quotes_a_worktree_path_with_spaces_and_an_apostrophe() {
    isolate_git_config();
    let temp = TempDir::new();
    git(
        temp.path(),
        &["init", "--template=", "-b", "main", "my repo's tree"],
    );
    let service = RepositoryService::new();
    let repository = service
        .open_repository(text(&temp.path().join("my repo's tree")))
        .unwrap();
    let preview = service
        .commit_preview(&repository, &repository.root, &plan("subject"))
        .unwrap();
    let path = temp.path().join("my repo's tree");
    assert_eq!(
        preview.command,
        format!(
            "git -c color.ui=false --no-pager -C '{}' commit -F -",
            text(&path).replace('\'', "'\\''")
        )
    );
}

#[test]
fn a_successful_preview_with_staged_changes_runs_no_commit() {
    let fixture = Fixture::new();
    fixture.stage("staged.txt", "staged\n");
    let head = fixture.head();
    fixture
        .service
        .commit_preview(&fixture.repository, &fixture.root, &plan("subject"))
        .unwrap();
    assert!(!fixture.argv_log.exists(), "no commit process ran");
    assert_eq!(fixture.head(), head);
}

#[test]
fn the_preview_of_a_registered_linked_worktree_targets_it_not_the_primary_worktree() {
    let fixture = Fixture::new();
    let topic = linked(&fixture.repo, "topic");
    let topic_path = GitPath::from(text(&fs::canonicalize(&topic).unwrap()));
    let preview = fixture
        .service
        .commit_preview(&fixture.repository, &topic_path, &plan("subject"))
        .unwrap();
    let target = OsString::from(text(&fs::canonicalize(&topic).unwrap()));
    let dir_flag = preview.argv.iter().position(|arg| arg == "-C").unwrap();
    assert_eq!(preview.argv[dir_flag + 1], target);
    assert_ne!(
        preview.argv[dir_flag + 1],
        OsString::from(text(&fs::canonicalize(&fixture.repo).unwrap()))
    );
    assert!(preview
        .command
        .contains(&format!("-C '{}'", text(Path::new(&target)))));
    assert!(!fixture.argv_log.exists(), "no commit process ran");
}

#[test]
fn the_preview_refuses_a_path_of_another_repository_like_the_commit_and_runs_no_commit() {
    let fixture = Fixture::new();
    let other = fixture._temp.path().join("other repo");
    git(
        fixture._temp.path(),
        &["init", "--template=", "-b", "main", "other repo"],
    );
    let foreign = GitPath::from(text(&other));
    let error = fixture
        .service
        .commit_preview(&fixture.repository, &foreign, &plan("subject"))
        .unwrap_err();
    assert_eq!(error, CoreError::PathOutsideRepository);
    assert_eq!(error.code(), "path_outside_repository");
    // A relative path is refused the same way the commit refuses it.
    assert_eq!(
        fixture
            .service
            .commit_preview(&fixture.repository, &GitPath::from("relative"), &plan("s"))
            .unwrap_err(),
        CoreError::PathOutsideRepository
    );
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    let refused = fixture
        .service
        .commit(
            &fixture.repository,
            &foreign,
            &plan("subject"),
            &snapshot,
            &CancelToken::new(),
            |_| {},
        )
        .unwrap_err();
    assert_eq!(refused, error);
    assert!(!fixture.argv_log.exists(), "no commit process ran");
}

#[test]
fn the_preview_refuses_an_invalid_plan_and_a_bare_repository_without_running_anything() {
    isolate_git_config();
    let service = RepositoryService::with_runner(
        GitRunner::new().with_program(PathBuf::from("/nonexistent/evolgit-no-git")),
    );
    let root = GitPath::from("/work/repo");
    let repository = fake_repository(root.clone());
    let error = service
        .commit_preview(&repository, &root, &plan("  "))
        .unwrap_err();
    assert_eq!(error, CoreError::InvalidCommitPlan(PlanError::EmptyMessage));
    assert_eq!(error.code(), "invalid_commit_plan");
    let mut reset = plan("subject");
    reset.reset_author = true;
    assert_eq!(
        service
            .commit_preview(&repository, &root, &reset)
            .unwrap_err(),
        CoreError::InvalidCommitPlan(PlanError::ResetAuthorWithoutAmend)
    );
}

fn fake_repository(root: GitPath) -> Repository {
    Repository {
        common_dir: root.clone(),
        root,
        kind: evolgit_core::RepositoryKind::Normal,
        is_linked_worktree: false,
        location: evolgit_core::LocationKind::Native,
        warnings: vec![],
        git: GitCapabilities {
            version: GitVersion {
                major: 2,
                minor: 50,
                patch: 0,
                raw: "git version 2.50.0".into(),
            },
            supports_path_format_absolute: true,
            supports_worktree_list_z: true,
        },
    }
}

#[test]
fn a_successful_commit_returns_the_new_head_and_records_the_message() {
    let fixture = Fixture::new();
    let before = fixture.head();
    fixture.stage("new.txt", "new\n");
    let snapshot = fixture.snapshot();
    let report = fixture
        .commit(&plan("added new\n\nwith a body"), &snapshot)
        .unwrap();
    let after = fixture.head();
    assert_ne!(before, after);
    let head = Ok(Some(after));
    let cancel_incomplete = false;
    assert_eq!(
        report.result,
        CommitResult::Committed {
            head,
            cancel_incomplete
        }
    );
    assert_eq!(
        String::from_utf8(git(&fixture.repo, &["log", "-1", "--format=%an <%ae>%n%B"])).unwrap(),
        "Example User <user@example.invalid>\nadded new\n\nwith a body\n\n"
    );
}

#[test]
fn a_commit_uses_the_reported_common_dir_if_it_cannot_be_canonicalized() {
    let fixture = Fixture::new();
    fixture.stage("new.txt", "new\n");
    let before = fixture.head();
    let unresolved = fixture.marker("unresolvable-git-dir");
    assert!(unresolved.canonicalize().is_err());
    let wrapper = fixture.marker("git-with-unresolvable-dir");
    // Simulate Git reporting a directory spelling the host cannot canonicalize.
    // The delegated commit itself still runs against the real checkout.
    write_executable(
        &wrapper,
        &format!(
            "case \"$*\" in *' rev-parse --path-format=absolute --git-dir'|*' rev-parse --path-format=absolute --git-common-dir') printf '%s\\n' '{}'; exit 0;; esac\nexec git \"$@\"",
            unresolved.display()
        ),
    );
    let service = RepositoryService::with_runner(GitRunner::new().with_program(wrapper));
    let repo = service.open_repository(text(&fixture.repo)).unwrap();
    assert_eq!(repo.common_dir, GitPath::from(text(&unresolved)));
    let snapshot = service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let report = service
        .commit(
            &repo,
            &repo.root,
            &plan("fallback"),
            &snapshot,
            &CancelToken::new(),
            |_| {},
        )
        .unwrap();
    let after = fixture.head();
    assert_ne!(before, after);
    assert_eq!(
        report.result,
        CommitResult::Committed {
            head: Ok(Some(after)),
            cancel_incomplete: false
        }
    );
    assert_eq!(
        git(&fixture.repo, &["log", "-1", "--format=%s"]),
        b"fallback\n"
    );
    assert_eq!(git(&fixture.repo, &["show", "HEAD:new.txt"]), b"new\n");
    assert_eq!(fs::read(fixture.repo.join("new.txt")).unwrap(), b"new\n");
}

#[test]
fn a_commit_on_an_unborn_branch_works() {
    let fixture = Fixture::build(false, true);
    fixture.stage("first.txt", "first\n");
    let snapshot = fixture.snapshot();
    let report = fixture.commit(&plan("first"), &snapshot).unwrap();
    assert_eq!(
        report.result,
        CommitResult::Committed {
            head: Ok(Some(fixture.head())),
            cancel_incomplete: false
        }
    );
}

#[test]
fn a_moved_head_is_refused_and_nothing_is_written() {
    let fixture = Fixture::new();
    fixture.stage("mine.txt", "mine\n");
    let snapshot = fixture.snapshot();
    let before = fixture.head();
    git(&fixture.repo, &["commit", "-m", "from the terminal"]);
    let outside = fixture.head();
    assert_ne!(before, outside);
    let error = fixture.commit(&plan("mine"), &snapshot).unwrap_err();
    assert_eq!(error.code(), "stale_snapshot");
    let CoreError::StaleSnapshot { drift } = error else {
        panic!("expected a stale snapshot");
    };
    let change = drift.head.unwrap();
    assert_eq!(change.before.oid.as_deref(), Some(before.as_str()));
    assert_eq!(change.after.oid.as_deref(), Some(outside.as_str()));
    assert_eq!(fixture.head(), outside, "no commit was created");
}

#[test]
fn a_changed_staged_set_is_refused_and_names_the_paths() {
    let fixture = Fixture::new();
    fixture.stage("reviewed.txt", "v1\n");
    fixture.stage("dropped.txt", "x\n");
    let snapshot = fixture.snapshot();
    let before = fixture.head();
    fixture.stage("extra.txt", "added from outside\n");
    fixture.stage("reviewed.txt", "v2\n");
    git(&fixture.repo, &["rm", "--cached", "-q", "dropped.txt"]);
    let error = fixture.commit(&plan("mine"), &snapshot).unwrap_err();
    let CoreError::StaleSnapshot { drift } = error else {
        panic!("expected a stale snapshot, got {error:?}");
    };
    assert_eq!(drift.head, None);
    assert_eq!(drift.staged_added, [GitPath::from("extra.txt")]);
    assert_eq!(drift.staged_removed, [GitPath::from("dropped.txt")]);
    assert_eq!(drift.staged_changed, [GitPath::from("reviewed.txt")]);
    assert_eq!(fixture.head(), before);
}

#[test]
fn the_staged_set_read_again_commits() {
    let fixture = Fixture::new();
    fixture.stage("a.txt", "a\n");
    let stale = fixture.snapshot();
    fixture.stage("b.txt", "b\n");
    assert!(fixture.commit(&plan("m"), &stale).is_err());
    let fresh = fixture.snapshot();
    assert!(matches!(
        fixture.commit(&plan("m"), &fresh).unwrap().result,
        CommitResult::Committed { .. }
    ));
}

#[test]
fn a_lock_released_during_the_retries_lets_the_commit_through() {
    let fixture = Fixture::new();
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    let lock = fixture.lock();
    fs::write(&lock, "").unwrap();
    let mut attempts = vec![];
    let (repo, root) = (&fixture.repository, &fixture.root);
    // Another Git process finishing: the lock goes away when the second attempt is reported.
    let report = fixture
        .service
        .commit_with_events(
            repo,
            root,
            &plan("after the lock"),
            &snapshot,
            &CancelToken::new(),
            |event| {
                if let CommitEvent::WaitingForLock { attempt, .. } = event {
                    attempts.push(attempt);
                    if attempt == 2 {
                        fs::remove_file(&lock).unwrap();
                    }
                }
            },
        )
        .unwrap();
    assert_eq!(attempts, [1, 2]);
    assert_eq!(
        report.result,
        CommitResult::Committed {
            head: Ok(Some(fixture.head())),
            cancel_incomplete: false
        }
    );
}

#[test]
fn the_lock_wait_reports_each_attempt_with_the_lock_path() {
    let fixture = Fixture::new();
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    let lock = fixture.lock();
    fs::write(&lock, "").unwrap();
    let mut events = vec![];
    let (repo, root) = (&fixture.repository, &fixture.root);
    let result = fixture.service.commit_with_events(
        repo,
        root,
        &plan("blocked"),
        &snapshot,
        &CancelToken::new(),
        |event| events.push(event),
    );
    assert_eq!(result.unwrap_err().code(), "index_locked");
    let counter: Vec<_> = events
        .iter()
        .map(|event| match event {
            CommitEvent::WaitingForLock { attempt, max, path } => {
                assert_eq!(
                    fs::canonicalize(path).unwrap(),
                    fs::canonicalize(&lock).unwrap()
                );
                (*attempt, *max)
            }
            other => panic!("unexpected event {other:?}"),
        })
        .collect();
    assert_eq!(counter, [(1, 5), (2, 5), (3, 5), (4, 5), (5, 5)]);
    assert!(lock.exists());
}

#[test]
fn output_chunks_arrive_as_events() {
    let fixture = Fixture::new();
    install_hook(&fixture, "echo from the hook");
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    let mut output = vec![];
    let (repo, root) = (&fixture.repository, &fixture.root);
    fixture
        .service
        .commit_with_events(
            repo,
            root,
            &plan("hooked"),
            &snapshot,
            &CancelToken::new(),
            |event| {
                if let CommitEvent::Output(chunk) = event {
                    output.extend(chunk.bytes);
                }
            },
        )
        .unwrap();
    assert!(String::from_utf8_lossy(&output).contains("from the hook"));
}

#[test]
fn a_lock_that_never_goes_away_is_reported_with_its_path_and_left_alone() {
    let fixture = Fixture::new();
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    let before = fixture.head();
    let lock = fixture.lock();
    fs::write(&lock, "").unwrap();
    let error = fixture.commit(&plan("blocked"), &snapshot).unwrap_err();
    assert_eq!(error.code(), "index_locked");
    let CoreError::IndexLocked { lock_path } = error else {
        panic!("expected index_locked");
    };
    assert_eq!(
        fs::canonicalize(lock_path).unwrap(),
        fs::canonicalize(&lock).unwrap()
    );
    assert!(lock.exists(), "EvolGit never deletes the lock");
    assert_eq!(fixture.head(), before);
}

#[test]
fn a_linked_worktree_reports_its_own_index_lock() {
    let fixture = Fixture::new();
    let topic = linked(&fixture.repo, "topic");
    let repository = fixture.service.open_repository(text(&topic)).unwrap();
    let root = repository.root.clone();
    fs::write(topic.join("t.txt"), "t\n").unwrap();
    git(&topic, &["add", "t.txt"]);
    let snapshot = fixture
        .service
        .commit_context(&repository, &root)
        .unwrap()
        .snapshot;
    let git_dir = String::from_utf8(git(&topic, &["rev-parse", "--absolute-git-dir"])).unwrap();
    let lock = PathBuf::from(git_dir.trim()).join("index.lock");
    fs::write(&lock, "").unwrap();
    let error = fixture
        .service
        .commit(
            &repository,
            &root,
            &plan("t"),
            &snapshot,
            &CancelToken::new(),
            |_| {},
        )
        .unwrap_err();
    let CoreError::IndexLocked { lock_path } = error else {
        panic!("expected index_locked, got {error:?}");
    };
    assert_eq!(
        fs::canonicalize(lock_path).unwrap(),
        fs::canonicalize(&lock).unwrap()
    );
}

#[test]
fn an_unset_identity_is_refused_before_anything_is_written() {
    let fixture = Fixture::build(true, false);
    fixture.stage("a.txt", "a\n");
    let context = fixture
        .service
        .commit_context(&fixture.repository, &fixture.root)
        .unwrap();
    assert!(context.identity.is_err());
    let before = fixture.head();
    let error = fixture
        .commit(&plan("no author"), &context.snapshot)
        .unwrap_err();
    assert_eq!(
        error,
        CoreError::IdentityUnset {
            missing_name: true,
            missing_email: true
        }
    );
    assert_eq!(error.code(), "identity_unset");
    assert_eq!(fixture.head(), before);
}

#[test]
fn an_invalid_plan_is_refused_before_anything_runs() {
    let fixture = Fixture::new();
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    assert_eq!(
        fixture.commit(&plan(""), &snapshot).unwrap_err(),
        CoreError::InvalidCommitPlan(PlanError::EmptyMessage)
    );
}

#[test]
fn git_refusing_the_commit_is_a_failed_result_with_the_retained_output() {
    let fixture = Fixture::new();
    let snapshot = fixture.snapshot();
    let before = fixture.head();
    let report = fixture.commit(&plan("nothing staged"), &snapshot).unwrap();
    assert_eq!(report.result, CommitResult::Failed { code: Some(1) });
    assert!(!report.output.stdout.is_empty() || !report.output.stderr.is_empty());
    assert_eq!(fixture.head(), before);
}

/// Cancels once the hook has created `marker` (waiting at most 20 s); the
/// returned handle yields whether it did.
fn cancel_when_exists(marker: PathBuf, cancel: &CancelToken) -> thread::JoinHandle<bool> {
    let cancel = cancel.clone();
    thread::spawn(move || {
        for _ in 0..1000 {
            if marker.exists() {
                cancel.cancel();
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        cancel.cancel();
        false
    })
}

fn install_hook(fixture: &Fixture, body: &str) {
    let hook = fixture.repo.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    write_executable(&hook, body);
}

#[test]
fn cancel_during_a_hook_reports_that_no_commit_was_created() {
    let fixture = Fixture::new();
    let (started, finished) = (
        fixture.marker("hook-started"),
        fixture.marker("hook-finished"),
    );
    install_hook(
        &fixture,
        &format!(
            "touch '{}'\nsleep 30\ntouch '{}'",
            started.display(),
            finished.display()
        ),
    );
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    let before = fixture.head();
    let cancel = CancelToken::new();
    let stopper = cancel_when_exists(started, &cancel);
    let (repo, root) = (&fixture.repository, &fixture.root);
    let report = fixture
        .service
        .commit(repo, root, &plan("slow hook"), &snapshot, &cancel, |_| {})
        .unwrap();
    assert!(stopper.join().unwrap(), "the hook never started");
    assert!(!finished.exists(), "the hook ran to the end");
    assert_eq!(
        report.result,
        CommitResult::Cancelled {
            head: Ok(Some(before.clone())),
            head_moved: Some(false)
        }
    );
    assert_eq!(report.index_changed, Some(false));
    assert_eq!(fixture.head(), before);
}

#[test]
fn a_head_read_failing_after_the_commit_keeps_the_committed_outcome_and_output() {
    let fixture = Fixture::new();
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    fs::write(format!("{}.fail-status", fixture.argv_log.display()), "").unwrap();
    let report = fixture.commit(&plan("kept"), &snapshot).unwrap();
    assert!(matches!(
        report.result,
        CommitResult::Committed { head: Err(_), .. }
    ));
    assert!(!report.output.stdout.is_empty() || !report.output.stderr.is_empty());
}

#[test]
fn cancel_after_a_soft_reset_by_another_process_reports_movement_only() {
    let fixture = Fixture::new();
    git(&fixture.repo, &["commit", "--allow-empty", "-m", "second"]);
    let (reset, finished) = (
        fixture.marker("hook-reset"),
        fixture.marker("hook-finished"),
    );
    install_hook(
        &fixture,
        &format!(
            "git reset --soft HEAD^\ntouch '{}'\nsleep 30\ntouch '{}'",
            reset.display(),
            finished.display()
        ),
    );
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    let cancel = CancelToken::new();
    let stopper = cancel_when_exists(reset, &cancel);
    let (repo, root) = (&fixture.repository, &fixture.root);
    let report = fixture
        .service
        .commit(repo, root, &plan("mine"), &snapshot, &cancel, |_| {})
        .unwrap();
    assert!(stopper.join().unwrap(), "the hook never reset HEAD");
    assert!(!finished.exists(), "the hook ran to the end");
    let CommitResult::Cancelled { head, head_moved } = report.result else {
        panic!("expected a cancelled commit");
    };
    assert_eq!((head, head_moved), (Ok(Some(fixture.head())), Some(true)));
}

#[test]
fn cancel_while_waiting_for_the_lock_reads_head_instead_of_assuming_it() {
    let fixture = Fixture::new();
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    git(
        &fixture.repo,
        &["commit", "--allow-empty", "-m", "from the terminal"],
    );
    fs::write(fixture.lock(), "").unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let (repo, root) = (&fixture.repository, &fixture.root);
    let report = fixture
        .service
        .commit(repo, root, &plan("mine"), &snapshot, &cancel, |_| {})
        .unwrap();
    assert_eq!(
        report.result,
        CommitResult::Cancelled {
            head: Ok(Some(fixture.head())),
            head_moved: Some(true)
        }
    );
    // The index was read too: the terminal commit took the staged file with it.
    assert_eq!(report.index_changed, Some(true));
}

#[test]
fn the_identity_is_what_git_records_from_author_and_committer_settings() {
    let fixture = Fixture::build(true, false);
    for (key, value) in [
        ("author.name", "Author Name"),
        ("author.email", "author@example.invalid"),
        ("committer.name", "Committer Name"),
        ("committer.email", "committer@example.invalid"),
    ] {
        git(&fixture.repo, &["config", key, value]);
    }
    fixture.stage("a.txt", "a\n");
    let context = fixture
        .service
        .commit_context(&fixture.repository, &fixture.root)
        .unwrap();
    let identity = context.identity.unwrap();
    assert_eq!(
        (identity.name.as_str(), identity.email.as_str()),
        ("Author Name", "author@example.invalid")
    );
    let report = fixture
        .commit(&plan("with sections"), &context.snapshot)
        .unwrap();
    assert!(matches!(report.result, CommitResult::Committed { .. }));
    assert_eq!(
        String::from_utf8(git(
            &fixture.repo,
            &["log", "-1", "--format=%an <%ae>|%cn <%ce>"]
        ))
        .unwrap(),
        "Author Name <author@example.invalid>|Committer Name <committer@example.invalid>\n"
    );
}

#[test]
fn the_author_settings_win_over_the_user_settings_in_the_context() {
    let fixture = Fixture::new();
    git(&fixture.repo, &["config", "author.name", "Author Name"]);
    git(
        &fixture.repo,
        &["config", "author.email", "author@example.invalid"],
    );
    let context = fixture
        .service
        .commit_context(&fixture.repository, &fixture.root)
        .unwrap();
    assert_eq!(context.identity.unwrap().name, "Author Name");
}

#[test]
fn a_blank_name_is_an_unset_identity_with_the_how_to_message() {
    let fixture = Fixture::build(true, false);
    git(&fixture.repo, &["config", "user.name", " "]);
    git(
        &fixture.repo,
        &["config", "user.email", "x@example.invalid"],
    );
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    let error = fixture.commit(&plan("blank"), &snapshot).unwrap_err();
    assert_eq!(error.code(), "identity_unset");
    assert!(error.to_string().contains("git config"));
}

#[test]
fn cancel_reports_that_a_hook_changed_the_staged_set() {
    let fixture = Fixture::new();
    let (staged, finished) = (
        fixture.marker("hook-staged"),
        fixture.marker("hook-finished"),
    );
    install_hook(
        &fixture,
        &format!(
            "echo extra > extra.txt\ngit add extra.txt\ntouch '{}'\nsleep 30\ntouch '{}'",
            staged.display(),
            finished.display()
        ),
    );
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    let cancel = CancelToken::new();
    let stopper = cancel_when_exists(staged, &cancel);
    let (repo, root) = (&fixture.repository, &fixture.root);
    let report = fixture
        .service
        .commit(repo, root, &plan("mine"), &snapshot, &cancel, |_| {})
        .unwrap();
    assert!(stopper.join().unwrap(), "the hook never staged the file");
    assert!(!finished.exists(), "the hook ran to the end");
    assert_eq!(
        report.result,
        CommitResult::Cancelled {
            head: Ok(Some(fixture.head())),
            head_moved: Some(false)
        }
    );
    assert_eq!(report.index_changed, Some(true));
}

#[test]
fn only_a_cancel_reports_the_index_state() {
    let fixture = Fixture::new();
    fixture.stage("a.txt", "a\n");
    let snapshot = fixture.snapshot();
    let report = fixture.commit(&plan("plain"), &snapshot).unwrap();
    assert_eq!(report.index_changed, None);
    assert!(!report.tree_check_failed);
}

#[test]
fn a_reword_whose_tree_cannot_be_read_afterwards_is_still_committed() {
    let fixture = Fixture::new();
    let snapshot = fixture.snapshot();
    // The wrapper fails `rev-parse HEAD^{tree}` once the commit has run.
    fs::write(format!("{}.fail-tree", fixture.argv_log.display()), "").unwrap();
    let reword = CommitPlan {
        mode: CommitMode::Reword,
        ..plan("reworded")
    };
    let report = fixture.commit(&reword, &snapshot).unwrap();
    assert!(matches!(report.result, CommitResult::Committed { .. }));
    assert!(report.tree_check_failed);
    assert_eq!(
        String::from_utf8(git(&fixture.repo, &["log", "-1", "--format=%s"])).unwrap(),
        "reworded\n"
    );
}

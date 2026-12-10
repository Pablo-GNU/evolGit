//! Commit handlers against real Git in disposable repositories, without a GUI.
//! Git runs through a wrapper that ignores the user's and system configuration,
//! so the identity is whatever the test sets. Hooks are `/bin/sh` scripts. This
//! is NOT Windows or WSL proof.
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

use evolgit_core::RepositoryService;
use evolgit_git::GitRunner;

use super::{
    commit::{cancel_commit, commit, commit_context, commit_preview},
    dto::{
        CommitContextDto, CommitEventDto, CommitFinalDto, CommitModeDto, CommitPlanDto,
        CommitStartedDto, HeadDto, IdentityDto, OpenOutcomeDto, OutputStreamDto, SigningDto,
        WorktreeDto,
    },
    handlers::{close_repository, list_worktrees, open_repository, AppState},
    tests::{
        assert_code, git, git_output, path_string,
        wsl::{debian, isolated_agent, unc},
        TempDir,
    },
};

/// Who serves the repository: the native service, or the real agent behind a
/// `\\wsl.localhost\Debian\...` path of an enabled distribution. The same tests run
/// on both, because the IPC contract is the same.
#[derive(Clone, Copy, Debug)]
enum Route {
    Native,
    Wsl,
}

impl Route {
    /// How a path of the disposable repositories is opened on this route.
    fn location(self, path: &Path) -> String {
        match self {
            Self::Native => path_string(path),
            Self::Wsl => unc("wsl.localhost", "Debian", path),
        }
    }
}

/// Runs `$name(route)` once per route, as `$name::native` and `$name::wsl`.
macro_rules! on_both_routes {
    ($($name:ident),* $(,)?) => {$(
        mod $name {
            #[test]
            fn native() {
                super::$name(super::Route::Native);
            }
            #[test]
            fn wsl() {
                super::$name(super::Route::Wsl);
            }
        }
    )*};
}

const TIMEOUT: Duration = Duration::from_secs(30);

/// Writes an executable `/bin/sh` script that is safe to run at once while other
/// tests fork. A script written in place can be inherited, still open for
/// writing, by a child another thread forks, and exec then fails with ETXTBSY
/// until that child execs. So: write `<name>.staging`, chmod, close, rename it
/// into place, then run it with `EVOLGIT_WARMUP` set (the script exits at once
/// then) until the exec succeeds, which proves no writer is left. Nothing opens
/// it for writing afterwards; a rewrite goes through a new staging file.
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

struct Fixture {
    temp: TempDir,
    repo: PathBuf,
    state: Arc<AppState>,
    id: String,
    root_raw: String,
}

impl Fixture {
    /// A repository with one commit, an identity and `staged.txt` staged.
    fn new(route: Route) -> Self {
        let fixture = Self::without_identity(route);
        git(&fixture.repo, &["config", "user.name", "Example User"]);
        git(&fixture.repo, &["config", "user.email", "user@example.invalid"]);
        fixture
    }

    fn without_identity(route: Route) -> Self {
        let temp = TempDir::new();
        let repo = temp.committed_repo();
        let state = match route {
            Route::Native => {
                let wrapper = temp.0.join("git-isolated.sh");
                write_executable(
                    &wrapper,
                    "export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1\nexec git \"$@\"",
                );
                AppState::with_service(RepositoryService::with_runner(
                    GitRunner::new().with_program(wrapper),
                ))
            }
            Route::Wsl => debian(isolated_agent(&temp)),
        };
        let state = Arc::new(state);
        let opened = open_repository(&state, route.location(&repo))
            .unwrap()
            .repository;
        let fixture = Self {
            temp,
            repo,
            state,
            id: opened.id,
            root_raw: opened.root.raw,
        };
        fixture.stage("staged.txt", "staged\n");
        fixture
    }

    fn stage(&self, name: &str, content: &str) {
        fs::write(self.repo.join(name), content).unwrap();
        git(&self.repo, &["add", name]);
    }

    fn hook(&self, name: &str, body: &str) {
        let dir = self.repo.join(".git/hooks");
        fs::create_dir_all(&dir).unwrap();
        write_executable(&dir.join(name), body);
    }

    fn context(&self) -> CommitContextDto {
        commit_context(&self.state, self.id.clone(), self.root_raw.clone()).unwrap()
    }

    fn start(
        &self,
        plan: CommitPlanDto,
        token: &str,
    ) -> Result<(CommitStartedDto, mpsc::Receiver<CommitEventDto>), super::error::IpcError> {
        let (sender, receiver) = mpsc::channel();
        let started = commit(
            &self.state,
            self.id.clone(),
            self.root_raw.clone(),
            plan,
            token.into(),
            move |event| {
                let _ = sender.send(event);
            },
        )?;
        Ok((started, receiver))
    }

    fn head(&self) -> String {
        let output = git_output(&self.repo, &["rev-parse", "HEAD"]);
        String::from_utf8(output.stdout).unwrap().trim().into()
    }

    fn log(&self, format: &str) -> String {
        let output = git_output(&self.repo, &["log", "-1", &format!("--format={format}")]);
        String::from_utf8(output.stdout).unwrap()
    }
}

fn plan(message: &str) -> CommitPlanDto {
    CommitPlanDto {
        message: message.into(),
        mode: CommitModeDto::New,
        reset_author: false,
        skip_hooks: false,
        sign_off: false,
        signing: SigningDto::FollowConfig,
        allow_empty: false,
        co_authors: vec![],
    }
}

/// Everything up to and including `Finished`; it must be the last event.
fn finish(receiver: &mpsc::Receiver<CommitEventDto>) -> (Vec<CommitEventDto>, CommitFinalDto) {
    let mut events = Vec::new();
    loop {
        match receiver.recv_timeout(TIMEOUT).unwrap() {
            CommitEventDto::Finished { result } => {
                assert!(
                    receiver.recv_timeout(Duration::from_millis(100)).is_err(),
                    "events after Finished"
                );
                return (events, result);
            }
            event => events.push(event),
        }
    }
}

fn error_code(result: &CommitFinalDto) -> &str {
    match result {
        CommitFinalDto::Error { code, .. } => code,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn a_commit_starts_at_once_and_finishes_with_the_new_head(route: Route) {
    let fixture = Fixture::new(route);
    let context = fixture.context();
    assert_eq!(context.staged.counts.added, 1);
    assert_eq!(context.tip.as_ref().unwrap().subject, "base");
    assert!(!context.tip.as_ref().unwrap().published);
    assert_eq!(
        context.identity,
        IdentityDto::Ok {
            name: "Example User".into(),
            email: "user@example.invalid".into()
        }
    );
    assert!(!context.snapshot_token.is_empty());

    let before = fixture.head();
    let message = CommitPlanDto {
        co_authors: vec!["Other User <other@example.invalid>".into()],
        sign_off: true,
        ..plan("Add staged\n\nA body with é.\n")
    };
    let (started, receiver) = fixture.start(message, &context.snapshot_token).unwrap();
    assert!(!started.operation_id.is_empty());
    let (_, result) = finish(&receiver);
    let CommitFinalDto::Committed {
        head: HeadDto::Commit { oid },
        cancel_incomplete: false,
        tree_check_failed: false,
    } = result
    else {
        panic!("not committed: {result:?}");
    };
    assert_eq!(oid, fixture.head());
    assert_ne!(oid, before);
    assert_eq!(fixture.log("%an <%ae>"), "Example User <user@example.invalid>\n");
    let body = fixture.log("%B");
    assert!(body.starts_with("Add staged\n\nA body with é.\n"), "{body}");
    assert!(body.contains("Co-authored-by: Other User <other@example.invalid>"));
    assert!(body.contains("Signed-off-by: Example User <user@example.invalid>"));

    // The commit is over, so its id is gone and the repository is free again.
    assert_code(
        cancel_commit(&fixture.state, started.operation_id),
        "unknown_operation",
    );
    fixture.stage("next.txt", "next\n");
    let next = fixture.context();
    let (_, receiver) = fixture.start(plan("Next"), &next.snapshot_token).unwrap();
    assert!(matches!(
        finish(&receiver).1,
        CommitFinalDto::Committed { .. }
    ));
}

fn the_preview_shows_the_command_and_the_final_message_without_writing(route: Route) {
    let fixture = Fixture::new(route);
    let before = fixture.head();
    let preview = commit_preview(
        &fixture.state,
        fixture.id.clone(),
        fixture.root_raw.clone(),
        CommitPlanDto {
            mode: CommitModeDto::Reword,
            co_authors: vec!["Other User <other@example.invalid>".into()],
            ..plan("Reword")
        },
    )
    .unwrap();
    assert!(preview.command.starts_with("git "), "{}", preview.command);
    assert!(preview.command.contains("commit -F - --amend --only"));
    assert_eq!(
        preview.message,
        "Reword\n\nCo-authored-by: Other User <other@example.invalid>\n"
    );
    assert_eq!(fixture.head(), before);
    assert_eq!(fixture.log("%s"), "base\n");

    assert_code(
        commit_preview(
            &fixture.state,
            fixture.id.clone(),
            fixture.root_raw.clone(),
            plan("  "),
        ),
        "invalid_commit_plan",
    );
    assert_code(
        commit_preview(
            &fixture.state,
            "r99".into(),
            fixture.root_raw.clone(),
            plan("m"),
        ),
        "unknown_repository",
    );
    assert_code(
        commit_preview(&fixture.state, fixture.id.clone(), "%%%=".into(), plan("m")),
        "invalid_path",
    );
}

fn hook_output_is_streamed_in_order_and_a_refusal_keeps_its_tail(route: Route) {
    let fixture = Fixture::new(route);
    fixture.hook(
        "pre-commit",
        "echo checking; echo lint: 2 problems >&2; echo done; exit 1",
    );
    let before = fixture.head();
    let token = fixture.context().snapshot_token;
    let (_, receiver) = fixture.start(plan("Blocked"), &token).unwrap();
    let (events, result) = finish(&receiver);

    let mut seqs = Vec::new();
    let (mut stdout, mut stderr) = (String::new(), String::new());
    for event in &events {
        let CommitEventDto::Output { seq, stream, text } = event else {
            panic!("unexpected event {event:?}");
        };
        seqs.push(*seq);
        match stream {
            OutputStreamDto::Stdout => stdout.push_str(text),
            OutputStreamDto::Stderr => stderr.push_str(text),
        }
    }
    assert!(!seqs.is_empty());
    assert!(seqs.iter().copied().eq(0..seqs.len() as u64), "{seqs:?}");
    // Git sends a hook's stdout to its own stderr, so both of the hook's streams arrive tagged stderr.
    assert_eq!(stdout, "");
    assert_eq!(stderr, "checking\nlint: 2 problems\ndone\n");

    let CommitFinalDto::Failed { code, output } = result else {
        panic!("not failed: {result:?}");
    };
    assert_eq!(code, Some(1));
    assert_eq!(output.stderr, "checking\nlint: 2 problems\ndone\n");
    assert_eq!(fixture.head(), before);

    // The same snapshot still describes what is staged: a skipped-hooks retry commits.
    let (_, receiver) = fixture
        .start(
            CommitPlanDto {
                skip_hooks: true,
                ..plan("Skipped")
            },
            &token,
        )
        .unwrap();
    let (events, result) = finish(&receiver);
    // Only Git's own summary: the skipped hook printed nothing.
    let text: String = events
        .iter()
        .map(|event| match event {
            CommitEventDto::Output { text, .. } => text.as_str(),
            other => panic!("unexpected event {other:?}"),
        })
        .collect();
    assert!(
        text.contains("Skipped") && !text.contains("checking"),
        "{text}"
    );
    assert!(matches!(result, CommitFinalDto::Committed { .. }));
}

fn cancel_stops_a_running_hook_and_reports_head(route: Route) {
    let fixture = Fixture::new(route);
    fixture.hook("pre-commit", "echo ready; sleep 60");
    let before = fixture.head();
    let token = fixture.context().snapshot_token;
    let (started, receiver) = fixture.start(plan("Never"), &token).unwrap();
    // The hook is running once its first line arrives.
    let CommitEventDto::Output { text, .. } = receiver.recv_timeout(TIMEOUT).unwrap() else {
        panic!("expected hook output first");
    };
    assert_eq!(text, "ready\n");
    let started_at = Instant::now();
    cancel_commit(&fixture.state, started.operation_id).unwrap();
    let (_, result) = finish(&receiver);
    assert!(started_at.elapsed() < Duration::from_secs(30));
    assert_eq!(
        result,
        CommitFinalDto::Cancelled {
            head: HeadDto::Commit {
                oid: before.clone()
            },
            head_moved: Some(false),
            // The hook staged nothing before Cancel stopped it.
            index_changed: Some(false),
        }
    );
    assert_eq!(fixture.head(), before);
    assert!(!fixture.repo.join(".git/index.lock").exists());
}

fn a_second_commit_of_the_same_repository_is_busy(route: Route) {
    let fixture = Fixture::new(route);
    fixture.hook("pre-commit", "echo ready; sleep 60");
    let token = fixture.context().snapshot_token;
    let (first, receiver) = fixture.start(plan("First"), &token).unwrap();
    receiver.recv_timeout(TIMEOUT).unwrap();
    assert_code(fixture.start(plan("Second"), &token), "commit_busy");

    // The same repository opened again is the same tab (T4), so the open registers
    // nothing; the guard is the repository's, not the handle's: still busy.
    let again = open_repository(&fixture.state, route.location(&fixture.repo)).unwrap();
    assert_eq!(again.outcome, OpenOutcomeDto::AlreadyOpen);
    assert_eq!(again.repository.id, fixture.id);
    // The review of the same worktree is the same one: it replaced the first token,
    // which is the token the "Third" commit below reads again.
    let again_token =
        commit_context(&fixture.state, fixture.id.clone(), fixture.root_raw.clone()).unwrap();
    let busy = commit(
        &fixture.state,
        fixture.id.clone(),
        fixture.root_raw.clone(),
        plan("Again"),
        again_token.snapshot_token.clone(),
        |_| {},
    );
    assert_code(busy, "commit_busy");

    // A genuinely different repository is not blocked by it.
    let elsewhere = TempDir::new();
    let other_repo = elsewhere.committed_repo();
    git(&other_repo, &["config", "user.name", "Other User"]);
    git(&other_repo, &["config", "user.email", "other@example.invalid"]);
    fs::write(other_repo.join("other.txt"), "other\n").unwrap();
    git(&other_repo, &["add", "other.txt"]);
    let other = open_repository(&fixture.state, route.location(&other_repo))
        .unwrap()
        .repository;
    let other_token =
        commit_context(&fixture.state, other.id.clone(), other.root.raw.clone()).unwrap();
    let (sender, other_receiver) = mpsc::channel();
    commit(
        &fixture.state,
        other.id,
        other.root.raw,
        plan("Other"),
        other_token.snapshot_token,
        move |event| {
            let _ = sender.send(event);
        },
    )
    .unwrap();
    assert!(matches!(
        finish(&other_receiver).1,
        CommitFinalDto::Committed { .. }
    ));

    cancel_commit(&fixture.state, first.operation_id).unwrap();
    assert!(matches!(
        finish(&receiver).1,
        CommitFinalDto::Cancelled { .. }
    ));
    // Once the final event is out the repository is free again.
    fixture.hook("pre-commit", "exit 0");
    let (_, receiver) = fixture
        .start(plan("Third"), &again_token.snapshot_token)
        .unwrap();
    assert!(matches!(
        finish(&receiver).1,
        CommitFinalDto::Committed { .. }
    ));
}

/// Closing a tab closes the app's handle only (`D3`): a commit that is already running
/// keeps running, keeps the repository busy until it ends, and the closed tab's review is
/// gone with it. Nothing on disk is touched.
fn closing_a_tab_keeps_its_running_commit_and_forgets_only_its_own_state(route: Route) {
    let fixture = Fixture::new(route);
    fixture.hook("pre-commit", "echo ready; sleep 60");
    let token = fixture.context().snapshot_token;
    let (started, receiver) = fixture.start(plan("First"), &token).unwrap();
    receiver.recv_timeout(TIMEOUT).unwrap();

    close_repository(&fixture.state, fixture.id.clone()).unwrap();
    assert_code(
        list_worktrees(&fixture.state, fixture.id.clone()),
        "unknown_repository",
    );
    assert!(fixture.repo.join(".git").is_dir());

    // The repository opens again as a new handle, and the closed tab's token names nothing.
    let reopened = open_repository(&fixture.state, route.location(&fixture.repo)).unwrap();
    assert_eq!(reopened.outcome, OpenOutcomeDto::Opened);
    assert_ne!(reopened.repository.id, fixture.id);
    assert_code(
        commit(
            &fixture.state,
            reopened.repository.id.clone(),
            reopened.repository.root.raw.clone(),
            plan("Second"),
            token,
            |_| {},
        ),
        "stale_snapshot",
    );

    // The guard is the repository's identity, not the handle: the running commit still holds it.
    let context = commit_context(
        &fixture.state,
        reopened.repository.id.clone(),
        reopened.repository.root.raw.clone(),
    )
    .unwrap();
    assert_code(
        commit(
            &fixture.state,
            reopened.repository.id,
            reopened.repository.root.raw,
            plan("Second"),
            context.snapshot_token,
            |_| {},
        ),
        "commit_busy",
    );

    cancel_commit(&fixture.state, started.operation_id).unwrap();
    assert!(matches!(
        finish(&receiver).1,
        CommitFinalDto::Cancelled { .. }
    ));
}

fn a_changed_staged_set_is_stale_and_nothing_is_written(route: Route) {
    let fixture = Fixture::new(route);
    let token = fixture.context().snapshot_token;
    fixture.stage("late.txt", "late\n");
    let before = fixture.head();
    let (_, receiver) = fixture.start(plan("Stale"), &token).unwrap();
    let (_, result) = finish(&receiver);
    let CommitFinalDto::Error { code, drift, .. } = result else {
        panic!("not refused: {result:?}");
    };
    assert_eq!(code, "stale_snapshot");
    let drift = drift.unwrap();
    assert_eq!(drift.staged_added.len(), 1);
    assert_eq!(drift.staged_added[0].display, "late.txt");
    assert!(drift.head.is_none());
    assert_eq!(fixture.head(), before);

    // Reviewing again gives a token that commits.
    let again = fixture.context();
    assert_eq!(again.staged.counts.total, 2);
    let (_, receiver) = fixture
        .start(plan("Reviewed"), &again.snapshot_token)
        .unwrap();
    assert!(matches!(
        finish(&receiver).1,
        CommitFinalDto::Committed { .. }
    ));
}

fn a_held_index_lock_is_reported_and_never_removed(route: Route) {
    let fixture = Fixture::new(route);
    let token = fixture.context().snapshot_token;
    let lock = fixture.repo.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let before = fixture.head();
    let (_, receiver) = fixture.start(plan("Locked"), &token).unwrap();
    let (events, result) = finish(&receiver);
    // Each look at the lock is reported for a visible retry counter, ending at the last attempt.
    let attempts: Vec<(u32, u32)> = events
        .iter()
        .map(|event| match event {
            CommitEventDto::WaitingForLock { attempt, max, path } => {
                assert!(path.ends_with("index.lock"), "{path}");
                (*attempt, *max)
            }
            other => panic!("unexpected event {other:?}"),
        })
        .collect();
    assert!(attempts.len() >= 2, "{attempts:?}");
    assert!(attempts.windows(2).all(|pair| pair[0].0 < pair[1].0));
    assert!(attempts.iter().all(|(attempt, max)| attempt <= max));
    let CommitFinalDto::Error {
        code, lock_path, ..
    } = result
    else {
        panic!("not refused: {result:?}");
    };
    assert_eq!(code, "index_locked");
    assert_eq!(Path::new(&lock_path.unwrap()), lock);
    assert!(lock.exists());
    assert_eq!(fixture.head(), before);
}

fn an_unset_identity_is_explained_in_the_context_and_refuses_the_commit(route: Route) {
    let fixture = Fixture::without_identity(route);
    let context = fixture.context();
    let IdentityDto::Unset {
        code,
        message,
        missing_name,
        missing_email,
    } = &context.identity
    else {
        panic!("identity should be unset: {:?}", context.identity);
    };
    assert_eq!(code, "identity_unset");
    assert!(
        message.contains("git config --global user.name"),
        "{message}"
    );
    assert!(*missing_name && *missing_email);
    // The rest of the editor still has its data.
    assert_eq!(context.staged.counts.total, 1);

    let before = fixture.head();
    let (_, receiver) = fixture
        .start(plan("No author"), &context.snapshot_token)
        .unwrap();
    let (_, result) = finish(&receiver);
    assert_eq!(error_code(&result), "identity_unset");
    assert_eq!(fixture.head(), before);
}

fn unknown_forged_foreign_and_replaced_tokens_are_refused_before_a_process_starts(route: Route) {
    let fixture = Fixture::new(route);
    let first = fixture.context().snapshot_token;
    let before = fixture.head();

    assert_code(fixture.start(plan("x"), "forged"), "stale_snapshot");
    assert_code(fixture.start(plan("x"), ""), "stale_snapshot");

    // A newer review replaces the older token.
    let second = fixture.context().snapshot_token;
    assert_ne!(first, second);
    assert_code(fixture.start(plan("x"), &first), "stale_snapshot");

    // A token of another repository: a tab of its own (opening this one again would
    // answer this tab, T4), so its review is not this one's.
    let elsewhere = TempDir::new();
    let other_repo = elsewhere.committed_repo();
    let other = open_repository(&fixture.state, route.location(&other_repo))
        .unwrap()
        .repository;
    let foreign = commit_context(&fixture.state, other.id.clone(), other.root.raw.clone()).unwrap();
    assert_code(
        fixture.start(plan("x"), &foreign.snapshot_token),
        "stale_snapshot",
    );

    // A token of another worktree of the same repository.
    git(
        &fixture.repo,
        &["worktree", "add", "-b", "topic", "../topic repo"],
    );
    let worktrees: Vec<WorktreeDto> = list_worktrees(&fixture.state, fixture.id.clone()).unwrap();
    let topic = worktrees.iter().find(|w| w.kind == "linked").unwrap();
    let topic_token = commit_context(&fixture.state, fixture.id.clone(), topic.path.raw.clone())
        .unwrap()
        .snapshot_token;
    assert_code(fixture.start(plan("x"), &topic_token), "stale_snapshot");

    // A token is dropped with its repository.
    close_repository(&fixture.state, other.id.clone()).unwrap();
    assert_code(
        commit(
            &fixture.state,
            other.id,
            other.root.raw,
            plan("x"),
            foreign.snapshot_token,
            |_| {},
        ),
        "unknown_repository",
    );

    // An invalid plan never starts a commit either, even with a good token.
    let good = {
        git(
            &fixture.repo,
            &["worktree", "remove", "--force", "../topic repo"],
        );
        fixture.context().snapshot_token
    };
    assert_code(fixture.start(plan("  "), &good), "invalid_commit_plan");
    assert_code(
        fixture.start(
            CommitPlanDto {
                co_authors: vec!["no email".into()],
                ..plan("x")
            },
            &good,
        ),
        "invalid_commit_plan",
    );
    assert_eq!(fixture.head(), before);
    // Nothing above made the repository busy.
    let (_, receiver) = fixture.start(plan("Fine"), &good).unwrap();
    assert!(matches!(
        finish(&receiver).1,
        CommitFinalDto::Committed { .. }
    ));
    drop(fixture.temp);
}

#[test]
fn cancelling_an_unknown_operation_is_a_stable_error() {
    let state = AppState::default();
    assert_code(cancel_commit(&state, "op99".into()), "unknown_operation");
    assert_code(cancel_commit(&state, String::new()), "unknown_operation");
}

/// A WSL repository whose distribution is not enabled has no agent, and Windows
/// Git is never run on a WSL path: the commit operations answer a stable error.
#[test]
fn a_wsl_path_served_natively_is_refused_and_nothing_runs() {
    let temp = TempDir::new();
    let repo = temp.committed_repo();
    let state = Arc::new(AppState::default());
    let opened = open_repository(&state, path_string(&repo))
        .unwrap()
        .repository;
    // The path now stands for one that Windows would reach through `\\wsl.localhost`.
    state.insert_unc_for_test(&opened.id, "Debian");
    let raw = opened.root.raw.clone();
    let id = opened.id;
    assert_code(
        commit_context(&state, id.clone(), raw.clone()),
        "wsl_commit_unavailable",
    );
    assert_code(
        commit_preview(&state, id.clone(), raw.clone(), plan("m")),
        "wsl_commit_unavailable",
    );
    assert_code(
        commit(&state, id, raw, plan("m"), "token".into(), |_| {}),
        "wsl_commit_unavailable",
    );
    // Nothing was written through any route.
    assert_eq!(
        String::from_utf8(git_output(&repo, &["log", "--format=%s"]).stdout).unwrap(),
        "base\n"
    );
}

/// Read A is held between the agent's answer and the app's registration while later
/// reads of the same worktree (more than the agent could keep) complete: the token
/// the UI ends up with, A's, must still commit, though nothing changed in the repository.
#[test]
fn a_read_that_registers_late_returns_a_token_that_commits() {
    let fixture = Fixture::new(Route::Wsl);
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let (gate, armed) = (
        std::sync::Mutex::new(gate),
        std::sync::atomic::AtomicBool::new(true),
    );
    let paused = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hook_paused = Arc::clone(&paused);
    let hook = move || {
        if armed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            hook_paused.store(true, std::sync::atomic::Ordering::SeqCst);
            // `release` is dropped when the test ends, however it ends.
            let _ = gate.lock().unwrap().recv_timeout(TIMEOUT);
        }
    };
    *fixture.state.commits.after_read.lock().unwrap() = Some(Arc::new(hook));
    let late = {
        let (state, id, raw) = (
            Arc::clone(&fixture.state),
            fixture.id.clone(),
            fixture.root_raw.clone(),
        );
        std::thread::spawn(move || commit_context(&state, id, raw))
    };
    let began = Instant::now();
    while !paused.load(std::sync::atomic::Ordering::SeqCst) {
        assert!(
            began.elapsed() < TIMEOUT,
            "the first read never reached the hold"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    for _ in 0..5 {
        fixture.context();
    }
    drop(release);
    let token = late.join().unwrap().unwrap().snapshot_token;
    let (_, receiver) = fixture.start(plan("Current"), &token).unwrap();
    assert!(matches!(
        finish(&receiver).1,
        CommitFinalDto::Committed { .. }
    ));
}

/// The agent process dying while a hook runs: the commit ends with an explicit
/// error that says its outcome is unknown, and the repository is free again.
#[test]
fn the_agent_dying_mid_commit_ends_it_with_an_explicit_error() {
    let fixture = Fixture::new(Route::Wsl);
    // The hook is its own `sleep` (`exec`) and records its pid, so the test can end it:
    // the agent is killed below, and nothing else would stop it for a minute.
    let hook_pid = fixture.repo.join("hook.pid");
    let body = format!(
        "echo $$ > '{}'; echo ready; exec sleep 60",
        hook_pid.display()
    );
    fixture.hook("pre-commit", &body);
    let token = fixture.context().snapshot_token;
    let (_, receiver) = fixture.start(plan("Orphaned"), &token).unwrap();
    // The hook is running once its first line arrives.
    receiver.recv_timeout(TIMEOUT).unwrap();
    let pid = fs::read_to_string(fixture.temp.0.join("agent.pid")).unwrap();
    let killed = Command::new("kill")
        .args(["-9", pid.trim()])
        .status()
        .unwrap();
    assert!(killed.success());

    let (_, result) = finish(&receiver);
    let hook = fs::read_to_string(&hook_pid).unwrap();
    assert!(Command::new("kill")
        .args(["-9", hook.trim()])
        .status()
        .unwrap()
        .success());
    let CommitFinalDto::Error { code, message, .. } = result else {
        panic!("not an error: {result:?}");
    };
    assert_eq!(code, "agent_failed");
    assert!(message.contains("outcome is unknown"), "{message}");
    // Nothing keeps the repository busy: the next commit is refused only for what
    // it is (the agent is backing off), not as `commit_busy`.
    let again = fixture.start(plan("Again"), &token);
    assert_ne!(
        again.err().map(|error| error.code),
        Some("commit_busy".into())
    );
}

#[test]
fn a_repository_closed_during_a_context_read_leaves_no_usable_token() {
    let temp = TempDir::new();
    let repo = temp.committed_repo();
    let gates = temp.0.join("gates");
    fs::create_dir(&gates).unwrap();
    // Git holds every `status` while `gates/gate` exists, until `gates/release` does.
    let wrapper = temp.0.join("git-gated.sh");
    write_executable(
        &wrapper,
        &format!(
            "case \" $* \" in *\" status \"*) if [ -e '{g}/gate' ]; then touch '{g}/reached'; while [ ! -e '{g}/release' ]; do sleep 0.01; done; fi;; esac\nexport GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1\nexec git \"$@\"",
            g = gates.display()
        ),
    );
    let state = Arc::new(AppState::with_service(RepositoryService::with_runner(
        GitRunner::new().with_program(wrapper),
    )));
    let opened = open_repository(&state, path_string(&repo))
        .unwrap()
        .repository;
    fs::write(gates.join("gate"), "").unwrap();

    let reader = {
        let (state, id, raw) = (
            Arc::clone(&state),
            opened.id.clone(),
            opened.root.raw.clone(),
        );
        std::thread::spawn(move || commit_context(&state, id, raw))
    };
    let started = Instant::now();
    while !gates.join("reached").exists() {
        assert!(started.elapsed() < TIMEOUT, "the read never reached Git");
        std::thread::sleep(Duration::from_millis(10));
    }
    // The repository is closed while its context is still being read.
    close_repository(&state, opened.id.clone()).unwrap();
    fs::write(gates.join("release"), "").unwrap();
    assert_code(reader.join().unwrap(), "unknown_repository");
    assert_code(
        commit(
            &state,
            opened.id,
            opened.root.raw,
            plan("x"),
            "any".into(),
            |_| {},
        ),
        "unknown_repository",
    );
}

on_both_routes!(
    a_commit_starts_at_once_and_finishes_with_the_new_head,
    the_preview_shows_the_command_and_the_final_message_without_writing,
    hook_output_is_streamed_in_order_and_a_refusal_keeps_its_tail,
    cancel_stops_a_running_hook_and_reports_head,
    a_second_commit_of_the_same_repository_is_busy,
    closing_a_tab_keeps_its_running_commit_and_forgets_only_its_own_state,
    a_changed_staged_set_is_stale_and_nothing_is_written,
    a_held_index_lock_is_reported_and_never_removed,
    an_unset_identity_is_explained_in_the_context_and_refuses_the_commit,
    unknown_forged_foreign_and_replaced_tokens_are_refused_before_a_process_starts,
);

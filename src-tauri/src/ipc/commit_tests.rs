//! Commit handlers against real Git in disposable repositories, without a GUI.
//! Git runs through a wrapper that ignores the user's and system configuration,
//! so the identity is whatever the test sets. Hooks are `/bin/sh` scripts. This
//! is NOT Windows or WSL proof.
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

use evolgit_core::RepositoryService;
use evolgit_git::GitRunner;

use super::commit::{worktree_discard, worktree_stage};
use super::{
    commit::{cancel_commit, commit, commit_context, commit_preview},
    dto::{
        CommitContextDto, CommitEventDto, CommitFinalDto, CommitModeDto, CommitPlanDto,
        CommitStartedDto, HeadDto, IdentityDto, OpenOutcomeDto, OutputStreamDto, SigningDto,
        WorktreeDto,
    },
    error::IpcError,
    handlers::{close_repository, list_worktrees, open_repository, AppState},
    tests::{
        assert_code, git, git_output, path_string,
        scripts::write_executable,
        wsl::{agent_binary, debian, isolated_agent, unc},
        TempDir,
    },
    worktree::{
        worktree_diff, worktree_discard_preview, WorktreeDiffRequest,
        WorktreeDiscardPreviewRequest, WorktreeDiscardRequest, WorktreeStageRequest,
    },
};
use evolgit_agent_client::{AgentClient, Launcher};
use evolgit_wire::{
    diff::{DiffContentDto, DiffSideDto},
    dto::PathDto,
    stage::{StageDirectionDto, StageEventDto, StageLockDto, StageScopeDto},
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
        git(
            &fixture.repo,
            &["config", "user.email", "user@example.invalid"],
        );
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
    assert_eq!(
        fixture.log("%an <%ae>"),
        "Example User <user@example.invalid>\n"
    );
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
    let index = git_output(&fixture.repo, &["ls-files", "--stage", "-z"]).stdout;
    let stage = worktree_stage(
        &fixture.state,
        WorktreeStageRequest {
            repository_id: fixture.id.clone(),
            worktree_path_raw: fixture.root_raw.clone(),
            direction: StageDirectionDto::Unstage,
            scope: StageScopeDto::All {},
            snapshot_token: token.clone(),
        },
        |_| panic!("a busy repository must not wait on Git's lock"),
    );
    assert_eq!(
        stage.unwrap_err(),
        IpcError::from(evolgit_core::CoreError::WriteBusy)
    );
    assert_eq!(
        git_output(&fixture.repo, &["ls-files", "--stage", "-z"]).stdout,
        index
    );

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
    git(
        &other_repo,
        &["config", "user.email", "other@example.invalid"],
    );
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
    let git_ran = temp.0.join("git-ran");
    let refuse_git = temp.0.join("refuse-git");
    let wrapper = temp.0.join("git");
    write_executable(
        &wrapper,
        &format!(
            "export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1\nif [ -e '{}' ]; then touch '{}'; exit 1; fi\nexec git \"$@\"",
            refuse_git.display(), git_ran.display()
        ),
    );
    let state = Arc::new(AppState::with_service(RepositoryService::with_runner(
        GitRunner::new().with_program(wrapper),
    )));
    let opened = open_repository(&state, path_string(&repo))
        .unwrap()
        .repository;
    // The path now stands for one that Windows would reach through `\\wsl.localhost`.
    state.insert_unc_for_test(&opened.id, "Debian");
    fs::write(refuse_git, "").unwrap();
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
    let refusal = IpcError::new(
        "wsl_commit_unavailable",
        "Windows Git cannot run on a WSL path; enable the distribution in EvolGit first",
    );
    let index = fs::read(repo.join(".git/index")).unwrap();
    let selection = serde_json::from_value(serde_json::json!({"scope": {"kind": "all"}})).unwrap();
    let preview_error = worktree_discard_preview(
        &state,
        WorktreeDiscardPreviewRequest {
            repository_id: id.clone(),
            worktree_path_raw: raw.clone(),
            selection,
        },
    )
    .unwrap_err();
    let stage_error = worktree_stage(
        &state,
        WorktreeStageRequest {
            repository_id: id.clone(),
            worktree_path_raw: raw.clone(),
            direction: StageDirectionDto::Stage,
            scope: StageScopeDto::All {},
            snapshot_token: "unused".into(),
        },
        |_| panic!("a native WSL handle must not wait"),
    )
    .unwrap_err();
    let commit_error = commit(&state, id, raw, plan("m"), "token".into(), |_| {}).unwrap_err();
    assert_eq!(
        [preview_error, stage_error, commit_error],
        [refusal.clone(), refusal.clone(), refusal]
    );
    assert!(!git_ran.exists(), "Windows Git must not run on a WSL path");
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(repo.join("tracked.txt")).unwrap(), b"base\n");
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

fn diff_and_all_file_and_hunk_actions_use_the_selected_worktree(route: Route) {
    let fixture = Fixture::new(route);
    let linked = fixture.temp.0.join("linked");
    git(
        &fixture.repo,
        &["worktree", "add", "-b", "topic", "../linked"],
    );
    let tree = list_worktrees(&fixture.state, fixture.id.clone())
        .unwrap()
        .into_iter()
        .find(|tree| tree.path.display == path_string(&linked))
        .unwrap();
    let raw = tree.path.raw;
    let tracked = PathDto::from(evolgit_git::path::GitPath::from("tracked.txt"));
    let new = PathDto::from(evolgit_git::path::GitPath::from("new[1].txt"));
    fs::write(linked.join("tracked.txt"), b"dirty\n").unwrap();
    fs::write(linked.join("new[1].txt"), b"new\n").unwrap();
    let main_index = fs::read(fixture.repo.join(".git/index")).unwrap();
    let linked_index = fixture.repo.join(".git/worktrees/linked/index");
    let before = fs::read(&linked_index).unwrap();
    let diff = |side, path_raw, snapshot_token| {
        worktree_diff(
            &fixture.state,
            WorktreeDiffRequest {
                repository_id: fixture.id.clone(),
                worktree_path_raw: raw.clone(),
                side,
                path_raw,
                snapshot_token,
            },
        )
    };
    let snapshot = || {
        commit_context(&fixture.state, fixture.id.clone(), raw.clone())
            .unwrap()
            .snapshot_token
    };
    let request = |direction, scope, snapshot_token| WorktreeStageRequest {
        repository_id: fixture.id.clone(),
        worktree_path_raw: raw.clone(),
        direction,
        scope,
        snapshot_token,
    };
    let run =
        |request| worktree_stage(&fixture.state, request, |_| panic!("unexpected lock event"));
    let file = StageScopeDto::File {
        path_raw: new.raw.clone(),
    };
    let is_safe = || {
        assert_eq!(
            fs::read(fixture.repo.join(".git/index")).unwrap(),
            main_index
        );
        assert_eq!(fs::read(linked.join("tracked.txt")).unwrap(), b"dirty\n");
        assert_eq!(fs::read(linked.join("new[1].txt")).unwrap(), b"new\n");
    };
    assert_eq!(
        diff(DiffSideDto::Untracked, new.raw.clone(), None)
            .unwrap()
            .content,
        DiffContentDto::Untracked {
            text: "new\n".into()
        }
    );
    #[cfg(unix)]
    {
        // A tokened diff cannot relax the original stat review in either store.
        // Wait past core's 2 s STABLE_STAMP_WINDOW, allowing for whole-second ctime.
        std::thread::sleep(std::time::Duration::from_secs(3));
        let token = snapshot();
        diff(
            DiffSideDto::Unstaged,
            tracked.raw.clone(),
            Some(token.clone()),
        )
        .unwrap();
        fs::File::open(linked.join("tracked.txt"))
            .unwrap()
            .set_modified(std::time::SystemTime::now())
            .unwrap();
        assert_code(
            run(request(
                StageDirectionDto::Stage,
                StageScopeDto::File {
                    path_raw: tracked.raw.clone(),
                },
                token,
            )),
            "stale_snapshot",
        );
        assert_eq!(fs::read(&linked_index).unwrap(), before);
        is_safe();
    }
    let token = snapshot();
    let patch = diff(
        DiffSideDto::Unstaged,
        tracked.raw.clone(),
        Some(token.clone()),
    )
    .unwrap();
    fs::write(linked.join("tracked.txt"), b"external\n").unwrap();
    assert_eq!(
        diff(
            DiffSideDto::Unstaged,
            tracked.raw.clone(),
            Some(token.clone())
        )
        .unwrap_err()
        .code,
        "stale_snapshot"
    );
    for scope in [
        StageScopeDto::File {
            path_raw: tracked.raw.clone(),
        },
        StageScopeDto::All {},
    ] {
        let bulk = matches!(scope, StageScopeDto::All {});
        let mut events = Vec::new();
        let error = worktree_stage(
            &fixture.state,
            request(StageDirectionDto::Stage, scope, token.clone()),
            |event| events.push(event),
        )
        .unwrap_err();
        if bulk {
            assert_eq!(
                events,
                [StageEventDto::Changed {
                    path: tracked.clone()
                }]
            );
        } else {
            assert!(events.is_empty());
        }
        assert_eq!(error.code, "stale_snapshot");
        assert_eq!(fs::read(&linked_index).unwrap(), before);
        assert_eq!(fs::read(linked.join("tracked.txt")).unwrap(), b"external\n");
        assert_eq!(
            fs::read(fixture.repo.join(".git/index")).unwrap(),
            main_index
        );
    }
    fs::write(linked.join("tracked.txt"), b"dirty\n").unwrap();
    let DiffContentDto::Patch { ref hunks, .. } = patch.content else {
        panic!("expected tracked file patch");
    };
    assert_eq!(fs::read(&linked_index).unwrap(), before);
    let fixtures: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/ipc/worktree-actions.json"
    ))
    .unwrap();
    assert_eq!(
        serde_json::to_value(hunks).unwrap(),
        fixtures["diffs"][0]["content"]["hunks"]
    );
    let expect_refusal = |actual: IpcError, index: usize| {
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            fixtures["refusals"][index]
        );
        assert_eq!(fs::read(&linked_index).unwrap(), before);
        is_safe();
    };
    expect_refusal(
        run(request(
            StageDirectionDto::Stage,
            file.clone(),
            fixture.context().snapshot_token,
        ))
        .unwrap_err(),
        1,
    );
    expect_refusal(
        run(request(
            StageDirectionDto::Stage,
            StageScopeDto::File {
                path_raw: "bad!".into(),
            },
            snapshot(),
        ))
        .unwrap_err(),
        3,
    );
    expect_refusal(
        diff(DiffSideDto::Unstaged, "bad!".into(), None).unwrap_err(),
        3,
    );

    let apply = |direction, scope| {
        let status = run(request(direction, scope, snapshot())).unwrap();
        let fresh =
            super::handlers::worktree_status(&fixture.state, fixture.id.clone(), raw.clone())
                .unwrap();
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            serde_json::to_value(fresh).unwrap()
        );
        is_safe();
        status.groups
    };
    let hunk = |review| StageScopeDto::Hunk {
        path_raw: tracked.raw.clone(),
        index: 0,
        review,
    };
    let staged = apply(StageDirectionDto::Stage, hunk(patch.hunk_review.unwrap()));
    assert_eq!(staged.staged.len(), 1);
    assert_eq!(staged.staged[0].path, tracked);
    assert_eq!(staged.untracked, std::slice::from_ref(&new));
    let staged_patch = diff(DiffSideDto::Staged, tracked.raw.clone(), None).unwrap();
    assert!(apply(
        StageDirectionDto::Unstage,
        hunk(staged_patch.hunk_review.unwrap())
    )
    .staged
    .is_empty());
    assert_eq!(
        apply(StageDirectionDto::Stage, file.clone()).staged[0].path,
        new
    );
    assert!(apply(StageDirectionDto::Unstage, file).staged.is_empty());
    assert_eq!(
        apply(StageDirectionDto::Stage, StageScopeDto::All {})
            .staged
            .len(),
        2
    );
    let after = apply(StageDirectionDto::Unstage, StageScopeDto::All {});
    assert!(after.staged.is_empty());
    assert_eq!(after.unstaged[0].path, tracked);
    assert_eq!(after.untracked, [new]);
}

fn stage_lock_events_and_commit_exclusion_use_one_write_slot(route: Route) {
    let temp = TempDir::new();
    let repo = temp.committed_repo();
    git(&repo, &["config", "user.name", "Example User"]);
    git(&repo, &["config", "user.email", "user@example.invalid"]);
    fs::write(repo.join("tracked.txt"), b"dirty\n").unwrap();
    let lock = repo.join(".git/index.lock");
    let wrapper = temp.0.join("git");
    write_executable(&wrapper, &format!(
        "export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1\ncase \" $* \" in *' add '*) printf late > '{}';; esac\nexport PATH=\"${{REAL_GIT_PATH:-$PATH}}\"\nexec git \"$@\"",
        lock.display(),
    ));
    let state = match route {
        Route::Native => AppState::with_service(RepositoryService::with_runner(GitRunner::new().with_program(wrapper))),
        Route::Wsl => debian(AgentClient::new(Launcher::new(
            "/bin/sh",
            [
                "-c".into(),
                "export REAL_GIT_PATH=\"$PATH\"; PATH=\"$1:$PATH\"; export PATH; exec \"$2\" --stdio".into(),
                "sh".into(),
                temp.0.clone().into_os_string(),
                agent_binary().into_os_string(),
            ],
        ))),
    };
    let opened = open_repository(&state, route.location(&repo))
        .unwrap()
        .repository;
    let fixture = Fixture {
        temp,
        repo,
        state: Arc::new(state),
        id: opened.id,
        root_raw: opened.root.raw,
    };
    let before = fs::read(fixture.repo.join(".git/index")).unwrap();
    let head = fixture.head();
    let token = fixture.context().snapshot_token;
    let request = || WorktreeStageRequest {
        repository_id: fixture.id.clone(),
        worktree_path_raw: fixture.root_raw.clone(),
        direction: StageDirectionDto::Stage,
        scope: StageScopeDto::All {},
        snapshot_token: token.clone(),
    };
    let wait = |attempt| {
        StageEventDto::WaitingForLock(StageLockDto {
            attempt,
            max: 5,
            path: path_string(&lock),
        })
    };
    let locked = IpcError::from(evolgit_core::CoreError::IndexLocked {
        lock_path: lock.clone(),
    });
    fs::write(&lock, "external").unwrap();
    let mut events = Vec::new();
    let error = worktree_stage(&fixture.state, request(), |event| {
        assert_eq!(event, wait(events.len() as u32 + 1));
        if events.is_empty() {
            let busy = fixture.start(plan("Must not start"), &token).unwrap_err();
            assert_eq!(busy, IpcError::from(evolgit_core::CoreError::WriteBusy));
            assert_eq!(fixture.head(), head);
        }
        events.push(event);
    })
    .unwrap_err();
    assert_eq!(error, locked);
    assert_eq!(events, (1..=5).map(wait).collect::<Vec<_>>());
    assert_eq!(fs::read(&lock).unwrap(), b"external");
    assert_eq!(fs::read(fixture.repo.join(".git/index")).unwrap(), before);

    fs::remove_file(&lock).unwrap();
    events.clear();
    let error = worktree_stage(&fixture.state, request(), |event| events.push(event)).unwrap_err();
    assert_eq!(error, locked);
    assert_eq!(
        events,
        [StageEventDto::WriteLocked {
            path: path_string(&lock)
        }]
    );
    assert_eq!(fs::read(&lock).unwrap(), b"late");
    assert_eq!(fs::read(fixture.repo.join(".git/index")).unwrap(), before);
    assert_eq!(
        fs::read(fixture.repo.join("tracked.txt")).unwrap(),
        b"dirty\n"
    );
    assert_eq!(fixture.head(), head);
}

fn discard_ipc_previews_the_selected_worktree_but_refuses_confirmation(route: Route) {
    use serde_json::{json, Value};
    use tauri::{
        ipc::{CallbackFn, InvokeBody},
        test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY},
        webview::InvokeRequest,
    };

    let fixture = Fixture::new(route);
    git(
        &fixture.repo,
        &["worktree", "add", "-b", "topic", "../linked"],
    );
    let linked = fixture.temp.0.join("linked");
    let tree = list_worktrees(&fixture.state, fixture.id.clone())
        .unwrap()
        .into_iter()
        .find(|tree| tree.path.display == path_string(&linked))
        .unwrap();
    fs::write(linked.join("tracked.txt"), b"dirty\n").unwrap();
    fs::write(linked.join("new.txt"), b"new\n").unwrap();
    let main_index = fs::read(fixture.repo.join(".git/index")).unwrap();
    let index = fixture.repo.join(".git/worktrees/linked/index");
    let before = fs::read(&index).unwrap();
    let lock = index.with_file_name("index.lock");
    fs::write(&lock, "external").unwrap();

    let app = mock_builder()
        .manage(Arc::clone(&fixture.state))
        .invoke_handler(tauri::generate_handler![
            crate::commands::worktree_discard_preview,
            crate::commands::worktree_discard,
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    let view = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let invoke = |cmd: &str, body: Value| {
        get_ipc_response(
            &view,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "tauri://localhost".parse().unwrap(),
                body: InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.into(),
            },
        )
        .map(|body| body.deserialize::<Value>().unwrap())
    };
    let expected: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/ipc/worktree-discard.json"
    ))
    .unwrap();
    let mut request = json!({
        "repositoryId": fixture.id,
        "worktreePathRaw": tree.path.raw,
        "selection": { "scope": { "kind": "all" }, "deleteNewFiles": true }
    });
    let preview = invoke("worktree_discard_preview", json!({ "request": request })).unwrap();
    assert_eq!(preview["worktree"], json!(tree.path));
    assert_eq!(
        preview["recoveryUnavailableReason"],
        expected["preview"]["recoveryUnavailableReason"]
    );
    assert_eq!(
        preview["steps"][0]["args"],
        expected["preview"]["steps"][0]["args"]
    );
    assert_eq!(preview["steps"][0]["paths"][0]["display"], "tracked.txt");
    assert_eq!(preview["steps"][1]["action"], "deleteUntracked");
    assert_eq!(preview["steps"][1]["paths"][0]["display"], "new.txt");
    assert_eq!(preview["excludedNewFiles"], json!([]));
    assert!(preview["review"]
        .as_str()
        .is_some_and(|review| !review.is_empty()));

    let mut invalid = request.clone();
    invalid["selection"]["scope"] = json!({ "kind": "file", "pathRaw": "bad!" });
    assert_eq!(
        invoke("worktree_discard_preview", json!({ "request": invalid })),
        Err(expected["refusals"][2].clone())
    );
    let mut hunk_request = request.clone();
    hunk_request["selection"]["scope"] = json!({
        "kind": "hunk", "pathRaw": "dHJhY2tlZC50eHQ=", "side": "unstaged",
        "index": 0, "review": "stale"
    });
    assert_eq!(
        invoke(
            "worktree_discard_preview",
            json!({ "request": hunk_request })
        ),
        Err(expected["refusals"][1].clone())
    );
    let diff = worktree_diff(
        &fixture.state,
        WorktreeDiffRequest {
            repository_id: fixture.id.clone(),
            worktree_path_raw: tree.path.raw.clone(),
            side: DiffSideDto::Unstaged,
            snapshot_token: None,
            path_raw: "dHJhY2tlZC50eHQ=".into(),
        },
    )
    .unwrap();
    hunk_request["selection"]["scope"]["review"] = json!(diff.hunk_review.unwrap());
    let hunk_preview = invoke(
        "worktree_discard_preview",
        json!({ "request": hunk_request }),
    )
    .unwrap();
    assert_eq!(hunk_preview["steps"], expected["hunkPreview"]["steps"]);
    request["review"] = preview["review"].clone();
    for change in [
        None,
        Some(("review", json!("forged"))),
        Some(("repositoryId", json!("closed"))),
    ] {
        let mut confirmation = request.clone();
        if let Some((field, value)) = change {
            confirmation[field] = value;
        }
        assert_eq!(
            invoke(
                "worktree_discard",
                json!({ "request": confirmation, "onEvent": "__CHANNEL__:0" })
            ),
            Err(expected["refusals"][0].clone())
        );
        assert_eq!(fs::read(&index).unwrap(), before);
        assert_eq!(fs::read(&lock).unwrap(), b"external");
        assert_eq!(
            fs::read(fixture.repo.join(".git/index")).unwrap(),
            main_index
        );
        assert_eq!(fs::read(linked.join("tracked.txt")).unwrap(), b"dirty\n");
        assert_eq!(fs::read(linked.join("new.txt")).unwrap(), b"new\n");
    }
}

on_both_routes!(
    discard_ipc_previews_the_selected_worktree_but_refuses_confirmation,
    diff_and_all_file_and_hunk_actions_use_the_selected_worktree,
    stage_lock_events_and_commit_exclusion_use_one_write_slot,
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

/// Run the app's post-gate plumbing against inert executors, never a bypass
/// in core or in the packaged agent.
fn discard_after_gate_routes_reserves_slot_and_relays_lock_wait(route: Route) {
    use evolgit_core::{DiscardEffect, DiscardResult, DiscardScope, LockAttempt};
    use evolgit_git::path::GitPath;
    use serde_json::{json, Value};

    let temp = TempDir::new();
    let repo = temp.committed_repo();
    fs::write(repo.join("tracked.txt"), b"dirty\n").unwrap();
    let lock = repo.join(".git/index.lock");
    fs::write(&lock, b"external").unwrap();
    let index = fs::read(repo.join(".git/index")).unwrap();
    let success = json!({
        "effects": [{"path": {"display": "tracked.txt", "raw": "dHJhY2tlZC50eHQ="},
                     "indexChanged": false, "worktreeChanged": true}],
        "unattemptedPaths": [],
    });
    let log = temp.0.join("discard-requests.jsonl");
    let native = AppState::default();
    let mut state = match route {
        Route::Native => native,
        Route::Wsl => {
            let mut repo_dto = open_repository(&native, path_string(&repo))
                .unwrap()
                .repository;
            repo_dto.id = "remote-repo".into();
            let script = temp.0.join("fake-discard-agent.sh");
            write_executable(
                &script,
                r#"
reply() {
    id=$(printf '%s' "$line" | sed 's/.*"id":\([0-9][0-9]*\).*/\1/')
    printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$1"
}
read -r line && reply '{"agentVersion":"0.0.0","protocolVersion":5}'
read -r line && reply "$1"
for op in op1 op2; do
    read -r line || exit 1
    printf '%s\n' "$line" >> "$2"
    printf '{"jsonrpc":"2.0","method":"worktree_discard/event","params":{"operationId":"%s","attempt":2,"max":5,"path":%s}}\n' "$op" "$3"
    reply "$4"
done
read -r _
"#,
            );
            debian(AgentClient::new(Launcher::new(
                script,
                [
                    serde_json::to_string(&repo_dto).unwrap().into(),
                    log.clone().into_os_string(),
                    json!(path_string(&lock)).to_string().into(),
                    success.to_string().into(),
                ],
            )))
        }
    };
    let opened = open_repository(&state, route.location(&repo))
        .unwrap()
        .repository;
    state.commits.discard_executor_for_test =
        Some(|repository, worktree, request, review, on_lock| {
            assert_eq!(*worktree, repository.root);
            assert_eq!(
                request.scope,
                DiscardScope::File(GitPath::from("tracked.txt"))
            );
            assert!(!request.delete_new_files);
            assert_eq!(review, "app-test-review");
            let lock = worktree.to_path_buf().unwrap().join(".git/index.lock");
            on_lock(LockAttempt { attempt: 2, max: 5 }, &lock);
            Ok(DiscardResult {
                effects: vec![DiscardEffect {
                    path: GitPath::from("tracked.txt"),
                    index_changed: Some(false),
                    worktree_changed: Some(true),
                }],
                ..DiscardResult::default()
            })
        });
    let state = Arc::new(state);
    let stage_snapshot = matches!(route, Route::Native).then(|| {
        commit_context(&state, opened.id.clone(), opened.root.raw.clone())
            .unwrap()
            .snapshot_token
    });
    let selection =
        json!({"scope": {"kind": "file", "pathRaw": "dHJhY2tlZC50eHQ="}, "deleteNewFiles": false});
    let request = || WorktreeDiscardRequest {
        repository_id: opened.id.clone(),
        worktree_path_raw: opened.root.raw.clone(),
        selection: serde_json::from_value(selection.clone()).unwrap(),
        review: "app-test-review".into(),
    };
    for _ in 0..2 {
        let mut events = Vec::new();
        let result = worktree_discard(&state, request(), |event| {
            events.push(event);
            let busy = if let Some(snapshot) = &stage_snapshot {
                worktree_stage(
                    &state,
                    WorktreeStageRequest {
                        repository_id: opened.id.clone(),
                        worktree_path_raw: opened.root.raw.clone(),
                        direction: StageDirectionDto::Stage,
                        scope: StageScopeDto::All {},
                        snapshot_token: snapshot.clone(),
                    },
                    |_| panic!("a busy stage must not wait"),
                )
                .unwrap_err()
            } else {
                worktree_discard(&state, request(), |_| {
                    panic!("a busy discard must not wait")
                })
                .unwrap_err()
            };
            assert_eq!(busy, IpcError::from(evolgit_core::CoreError::WriteBusy));
        })
        .unwrap();
        assert_eq!(
            events,
            [StageLockDto {
                attempt: 2,
                max: 5,
                path: path_string(&lock)
            }]
        );
        assert_eq!(serde_json::to_value(result).unwrap(), success);
    }
    if matches!(route, Route::Wsl) {
        let requests: Vec<Value> = fs::read_to_string(log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(requests.len(), 2);
        for (request, operation_id) in requests.iter().zip(["op1", "op2"]) {
            assert_eq!(request["method"], "worktree_discard");
            assert_eq!(
                request["params"],
                json!({
                    "repositoryId": "remote-repo", "worktreePathRaw": opened.root.raw,
                    "selection": selection, "review": "app-test-review", "operationId": operation_id,
                })
            );
        }
    }
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(&lock).unwrap(), b"external");
    assert_eq!(fs::read(repo.join("tracked.txt")).unwrap(), b"dirty\n");
}

on_both_routes!(discard_after_gate_routes_reserves_slot_and_relays_lock_wait);

/// Independent verifier probes for slice 5 T5/T6 (risk items 1 and 4).
mod verifier_probes {
    use super::*;
    use crate::ipc::commit::worktree_discard;
    use crate::ipc::worktree::{
        worktree_discard_preview, WorktreeDiscardPreviewRequest, WorktreeDiscardRequest,
    };
    use evolgit_wire::discard::DiscardSelectionDto;

    fn selection(value: serde_json::Value) -> DiscardSelectionDto {
        serde_json::from_value(value).unwrap()
    }

    fn linked(fixture: &Fixture) -> (PathBuf, String) {
        git(
            &fixture.repo,
            &["worktree", "add", "-b", "topic", "../linked"],
        );
        let linked = fixture.temp.0.join("linked");
        let tree = list_worktrees(&fixture.state, fixture.id.clone())
            .unwrap()
            .into_iter()
            .find(|tree| tree.path.display == path_string(&linked))
            .unwrap();
        (linked, tree.path.raw)
    }

    /// V1: a running Commit in the main worktree blocks staging in a linked
    /// worktree of the same repository (one write slot per common Git dir),
    /// and a second stage while a stage waits on Git's lock is busy too.
    fn v1_one_write_slot_across_worktrees_and_between_stages(route: Route) {
        let fixture = Fixture::new(route);
        let (linked, raw) = linked(&fixture);
        fs::write(linked.join("tracked.txt"), b"dirty\n").unwrap();
        let linked_index = fixture.repo.join(".git/worktrees/linked/index");
        let before = fs::read(&linked_index).unwrap();
        let linked_token = commit_context(&fixture.state, fixture.id.clone(), raw.clone())
            .unwrap()
            .snapshot_token;
        let request = || WorktreeStageRequest {
            repository_id: fixture.id.clone(),
            worktree_path_raw: raw.clone(),
            direction: StageDirectionDto::Stage,
            scope: StageScopeDto::All {},
            snapshot_token: linked_token.clone(),
        };

        fixture.hook("pre-commit", "echo ready; sleep 60");
        let token = fixture.context().snapshot_token;
        let (first, receiver) = fixture.start(plan("First"), &token).unwrap();
        receiver.recv_timeout(TIMEOUT).unwrap();
        let busy = worktree_stage(&fixture.state, request(), |_| {
            panic!("a busy repository must not wait on Git's lock")
        });
        assert_eq!(
            busy.unwrap_err(),
            IpcError::from(evolgit_core::CoreError::WriteBusy)
        );
        assert_eq!(fs::read(&linked_index).unwrap(), before);
        cancel_commit(&fixture.state, first.operation_id).unwrap();
        assert!(matches!(
            finish(&receiver).1,
            CommitFinalDto::Cancelled { .. }
        ));

        // A stage waiting on a held lock owns the slot: a second stage is busy.
        let lock = linked_index.with_file_name("index.lock");
        fs::write(&lock, "external").unwrap();
        let mut second = None;
        let error = worktree_stage(&fixture.state, request(), |_| {
            if second.is_none() {
                second = Some(worktree_stage(&fixture.state, request(), |_| {
                    panic!("the second stage must not wait")
                }));
            }
        })
        .unwrap_err();
        assert_eq!(error.code, "index_locked");
        assert_eq!(
            second.unwrap().unwrap_err(),
            IpcError::from(evolgit_core::CoreError::WriteBusy)
        );
        assert_eq!(fs::read(&lock).unwrap(), b"external");
        assert_eq!(fs::read(&linked_index).unwrap(), before);
        fs::remove_file(&lock).unwrap();
        // The slot is free after the refusal.
        let status = worktree_stage(&fixture.state, request(), |_| panic!("free lock")).unwrap();
        assert_eq!(status.groups.staged.len(), 1);
    }

    /// V2: genuine waits still count, and a lock released mid-wait lets the
    /// single reviewed write through (no WriteLocked event).
    fn v2_genuine_waits_count_then_write_once(route: Route) {
        let fixture = Fixture::new(route);
        fs::write(fixture.repo.join("tracked.txt"), b"dirty\n").unwrap();
        let lock = fixture.repo.join(".git/index.lock");
        fs::write(&lock, "external").unwrap();
        let token = fixture.context().snapshot_token;
        let mut events = Vec::new();
        let status = worktree_stage(
            &fixture.state,
            WorktreeStageRequest {
                repository_id: fixture.id.clone(),
                worktree_path_raw: fixture.root_raw.clone(),
                direction: StageDirectionDto::Stage,
                scope: StageScopeDto::All {},
                snapshot_token: token,
            },
            |event| {
                events.push(event);
                if events.len() == 2 {
                    fs::remove_file(&lock).unwrap();
                }
            },
        )
        .unwrap();
        let wait = |attempt| {
            StageEventDto::WaitingForLock(StageLockDto {
                attempt,
                max: 5,
                path: path_string(&lock),
            })
        };
        assert_eq!(events, [wait(1), wait(2)]);
        assert!(status.groups.unstaged.is_empty());
        assert_eq!(
            git_output(&fixture.repo, &["diff", "--cached", "--name-only"]).stdout,
            b"staged.txt\ntracked.txt\n"
        );
    }

    /// V3: Discard confirmation for file, hunk and all scopes is refused with
    /// `discard_unavailable` even while a Commit owns the write slot, before
    /// any lock wait, and nothing changes; preview still reports recovery
    /// unavailable for every scope.
    fn v3_gate_precedes_slot_for_every_scope(route: Route) {
        let fixture = Fixture::new(route);
        fs::write(fixture.repo.join("tracked.txt"), b"base\ndirty\n").unwrap();
        fs::write(fixture.repo.join("new.txt"), b"new\n").unwrap();
        let preview = |selection| {
            worktree_discard_preview(
                &fixture.state,
                WorktreeDiscardPreviewRequest {
                    repository_id: fixture.id.clone(),
                    worktree_path_raw: fixture.root_raw.clone(),
                    selection,
                },
            )
        };
        let all = preview(selection(
            serde_json::json!({"scope": {"kind": "all"}, "deleteNewFiles": true}),
        ))
        .unwrap();
        let tracked_raw = all.steps[0].paths[0].raw.clone();
        let diff = worktree_diff(
            &fixture.state,
            WorktreeDiffRequest {
                repository_id: fixture.id.clone(),
                worktree_path_raw: fixture.root_raw.clone(),
                side: DiffSideDto::Unstaged,
                snapshot_token: None,
                path_raw: tracked_raw.clone(),
            },
        )
        .unwrap();
        let hunk_review = serde_json::to_value(&diff).unwrap()["hunkReview"]
            .as_str()
            .unwrap()
            .to_owned();
        let selections = [
            serde_json::json!({"scope": {"kind": "all"}, "deleteNewFiles": true}),
            serde_json::json!({"scope": {"kind": "file", "pathRaw": tracked_raw}}),
            serde_json::json!({"scope": {"kind": "hunk", "pathRaw": tracked_raw, "side": "unstaged", "index": 0, "review": hunk_review}}),
        ];
        fixture.hook("pre-commit", "echo ready; sleep 60");
        let token = fixture.context().snapshot_token;
        let (first, receiver) = fixture.start(plan("First"), &token).unwrap();
        receiver.recv_timeout(TIMEOUT).unwrap();
        // Snapshot after the Commit started: it refreshes the cache-tree.
        let index = fs::read(fixture.repo.join(".git/index")).unwrap();
        for value in selections {
            let reviewed = preview(selection(value.clone())).unwrap();
            assert_eq!(
                reviewed.recovery_unavailable_reason,
                evolgit_core::DISCARD_UNAVAILABLE_REASON
            );
            let refusal = worktree_discard(
                &fixture.state,
                WorktreeDiscardRequest {
                    repository_id: fixture.id.clone(),
                    worktree_path_raw: fixture.root_raw.clone(),
                    selection: selection(value),
                    review: reviewed.review.clone(),
                },
                |_| panic!("the gate must not start a lock wait"),
            )
            .unwrap_err();
            assert_eq!(refusal.code, "discard_unavailable");
            assert_eq!(refusal.message, evolgit_core::DISCARD_UNAVAILABLE_REASON);
            assert_eq!(fs::read(fixture.repo.join(".git/index")).unwrap(), index);
            assert_eq!(
                fs::read(fixture.repo.join("tracked.txt")).unwrap(),
                b"base\ndirty\n"
            );
            assert_eq!(fs::read(fixture.repo.join("new.txt")).unwrap(), b"new\n");
        }
        cancel_commit(&fixture.state, first.operation_id).unwrap();
        assert!(matches!(
            finish(&receiver).1,
            CommitFinalDto::Cancelled { .. }
        ));
    }

    /// V4: a Git older than 2.26 on PATH after Open is refused at preview with
    /// the typed capability refusal on both routes; nothing changes.
    fn v4_old_git_is_refused_at_preview(route: Route) {
        let temp = TempDir::new();
        let repo = temp.committed_repo();
        fs::write(repo.join("tracked.txt"), b"dirty\n").unwrap();
        let marker = temp.0.join("old");
        let bin = temp.0.join("bin");
        fs::create_dir_all(&bin).unwrap();
        write_executable(
            &bin.join("git"),
            &format!(
                "export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1\nif [ -e '{}' ]; then for a in \"$@\"; do case \"$a\" in --version|version) echo 'git version 2.25.4'; exit 0;; --pathspec-from-file=*|--pathspec-file-nul) exit 129;; esac; done; fi\nexport PATH=\"${{REAL_GIT_PATH:-$PATH}}\"\nexec git \"$@\"",
                marker.display()
            ),
        );
        let state = match route {
            Route::Native => AppState::with_service(RepositoryService::with_runner(
                GitRunner::new().with_program(bin.join("git")),
            )),
            Route::Wsl => debian(AgentClient::new(Launcher::new(
                "/bin/sh",
                [
                    "-c".into(),
                    "export REAL_GIT_PATH=\"$PATH\"; PATH=\"$1:$PATH\"; export PATH; exec \"$2\" --stdio".into(),
                    "sh".into(),
                    bin.clone().into_os_string(),
                    agent_binary().into_os_string(),
                ],
            ))),
        };
        let opened = open_repository(&state, route.location(&repo))
            .unwrap()
            .repository;
        let index = fs::read(repo.join(".git/index")).unwrap();
        let request = || WorktreeDiscardPreviewRequest {
            repository_id: opened.id.clone(),
            worktree_path_raw: opened.root.raw.clone(),
            selection: selection(serde_json::json!({"scope": {"kind": "all"}})),
        };
        // Sanity: with a current Git the preview works.
        assert!(worktree_discard_preview(&state, request()).is_ok());
        fs::write(&marker, "").unwrap();
        let refusal = worktree_discard_preview(&state, request()).unwrap_err();
        assert_eq!(refusal.code, "discard_missing_capability");
        assert_eq!(
            refusal.message,
            "Discard needs Git 2.26 or newer for --pathspec-from-file and --pathspec-file-nul."
        );
        assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
        assert_eq!(fs::read(repo.join("tracked.txt")).unwrap(), b"dirty\n");
    }

    /// V5: the real agent binary, reached directly (no desktop gate in
    /// front), refuses a valid all-scope confirmation with deletion opt-in
    /// and a free lock; nothing is deleted or restored.
    #[test]
    fn v5_real_agent_refuses_a_valid_bulk_confirmation() {
        let temp = TempDir::new();
        let repo = temp.committed_repo();
        fs::write(repo.join("tracked.txt"), b"dirty\n").unwrap();
        fs::write(repo.join("new.txt"), b"new\n").unwrap();
        let index = fs::read(repo.join(".git/index")).unwrap();
        let client = isolated_agent(&temp);
        let opened = client.open_repository(&path_string(&repo)).unwrap();
        let raw = opened.repository.root.raw.clone();
        let chosen =
            selection(serde_json::json!({"scope": {"kind": "all"}, "deleteNewFiles": true}));
        let preview = client
            .worktree_discard_preview(&opened.handle, &raw, &chosen)
            .unwrap();
        assert_eq!(preview.steps.len(), 2);
        let running = client
            .start_discard(&opened.handle, &raw, &chosen, &preview.review, "probe-op")
            .unwrap();
        let error = client
            .wait_discard(running, |_| panic!("no lock wait"))
            .unwrap_err();
        assert_eq!(error.code, "discard_unavailable");
        assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
        assert_eq!(fs::read(repo.join("tracked.txt")).unwrap(), b"dirty\n");
        assert_eq!(fs::read(repo.join("new.txt")).unwrap(), b"new\n");
    }

    on_both_routes!(
        v1_one_write_slot_across_worktrees_and_between_stages,
        v2_genuine_waits_count_then_write_once,
        v3_gate_precedes_slot_for_every_scope,
        v4_old_git_is_refused_at_preview,
    );
}

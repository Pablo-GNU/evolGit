#![allow(clippy::unwrap_used)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(unix)]
use evolgit_agent_client::{AgentClient, Launcher};
use evolgit_core::{Host, RepositoryService};
use evolgit_git::GitRunner;
use evolgit_wire::environments::EnvironmentDto;

#[cfg(not(windows))]
use super::dto::WarningDto;
#[cfg(unix)]
use super::{base64, handlers::WslAgents};
use super::{
    dto::{BranchHeadDto, LocationCheckDto, LocationCheckStateDto, LocationDto, OpenOutcomeDto},
    error::IpcError,
    handlers::{
        check_location, close_repository, list_worktrees, open_repository, recent_repositories,
        worktree_status, AppState,
    },
};
use crate::recent::RecentStore;

pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    pub(super) fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = env::temp_dir().join(format!("evolgit-t6-{}-{nonce}-{sequence}", process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub(super) fn committed_repo(&self) -> PathBuf {
        git(&self.0, &["init", "--template=", "-b", "main", "main repo"]);
        let repo = self.0.join("main repo");
        git(&repo, &["config", "core.autocrlf", "false"]);
        git(&repo, &["config", "status.renames", "true"]);
        fs::write(repo.join("tracked.txt"), "base\n").unwrap();
        fs::write(repo.join("rename me.txt"), "rename base\n").unwrap();
        git(&repo, &["add", "tracked.txt", "rename me.txt"]);
        git(&repo, &["commit", "-m", "base"]);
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

fn git_command(cwd: &Path) -> Command {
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
            "user.name=App Test",
            "-c",
            "user.email=app@example.invalid",
        ])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("LC_ALL", "C");
    command
}

pub(super) fn git_output(cwd: &Path, args: &[&str]) -> Output {
    git_command(cwd).args(args).output().unwrap()
}

pub(super) fn git(cwd: &Path, args: &[&str]) {
    let output = git_output(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(super) fn path_string(path: &Path) -> String {
    path.to_str().unwrap().into()
}

/// A forward-slash UNC spelling routes natively with Host::Windows and still
/// reaches the disposable native filesystem when the test runs on Linux.
pub(super) fn path_for_windows_host(path: &Path) -> String {
    let path = path_string(path);
    if cfg!(unix) {
        format!("/{path}")
    } else {
        path
    }
}

pub(super) fn assert_code<T: std::fmt::Debug>(result: Result<T, IpcError>, expected: &str) {
    let value = serde_json::to_value(result.unwrap_err()).unwrap();
    assert_eq!(value["code"], expected);
    assert!(!value["message"].as_str().unwrap().is_empty());
}

#[test]
fn opens_lists_reports_status_and_closes_by_opaque_id() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let topic = temp.0.join("topic repo");
    let removed = temp.0.join("removed repo");
    git(&main, &["worktree", "add", "-b", "topic", "../topic repo"]);
    git(&main, &["worktree", "add", "--detach", "../removed repo"]);
    git(
        &main,
        &[
            "worktree",
            "lock",
            "--reason",
            "fixture lock",
            "../removed repo",
        ],
    );
    git(&topic, &["branch", "--set-upstream-to=main"]);
    fs::write(main.join("tracked.txt"), "main change\n").unwrap();
    git(&main, &["commit", "-am", "main change"]);
    fs::write(topic.join("tracked.txt"), "topic change\n").unwrap();
    git(&topic, &["commit", "-am", "topic change"]);
    let merge = git_output(&topic, &["merge", "--no-edit", "main"]);
    assert_eq!(merge.status.code(), Some(1));
    git(&topic, &["mv", "rename me.txt", "renamed file.txt"]);
    fs::write(topic.join("renamed file.txt"), "dirty\n").unwrap();
    fs::write(topic.join("new file.txt"), "untracked\n").unwrap();

    let state = AppState::default();
    let first = open_repository(&state, path_string(&main))
        .unwrap()
        .repository;
    // A linked worktree is the same repository (T4): its folder answers the same tab,
    // and the worktree is the listing's, not another handle.
    let via_worktree = open_repository(&state, path_string(&topic)).unwrap();
    assert_eq!(via_worktree.outcome, OpenOutcomeDto::AlreadyOpen);
    assert_eq!(via_worktree.repository.id, first.id);
    assert_eq!(&*first.id, "r1");
    assert_eq!(first.kind, "normal");
    assert!(!first.is_linked_worktree);
    assert!(matches!(first.location, LocationDto::Native));
    assert!(first.warnings.is_empty());
    assert!(first.git.version.starts_with("git version "));
    assert!(first.git.supports_path_format_absolute && first.git.supports_worktree_list_z);

    let entries = list_worktrees(&state, first.id.clone()).unwrap();
    assert_eq!(entries.len(), 3);
    let main_entry = entries.iter().find(|entry| entry.kind == "main").unwrap();
    assert_eq!(main_entry.path, first.root);
    assert!(main_entry.is_selected_root);
    let selected = entries
        .iter()
        .find(|entry| entry.branch.as_deref() == Some("refs/heads/topic"))
        .unwrap();
    // Git uses forward slashes on Windows; compare native paths, not their spelling.
    assert_eq!(Path::new(&selected.path.display), topic.as_path());
    assert!(!selected.is_selected_root);
    assert_eq!(selected.kind, "linked");
    assert_eq!(selected.branch.as_deref(), Some("refs/heads/topic"));
    assert!(selected.exists_on_disk && selected.head.is_some());
    let detached = entries.iter().find(|entry| entry.detached).unwrap();
    assert!(detached.branch.is_none());
    assert_eq!(
        detached.locked.as_ref().unwrap().reason.as_deref(),
        Some("fixture lock")
    );
    let detached_status =
        worktree_status(&state, first.id.clone(), detached.path.raw.clone()).unwrap();
    assert!(matches!(
        detached_status.branch.head,
        BranchHeadDto::Detached
    ));
    assert!(detached_status.branch.upstream.is_none());
    assert!(
        detached_status.groups.staged.is_empty() && detached_status.groups.conflicted.is_empty()
    );

    let status = worktree_status(&state, first.id.clone(), selected.path.raw.clone()).unwrap();
    assert_eq!(&status.worktree, selected);
    assert_eq!(status.branch.oid, selected.head);
    assert!(matches!(status.branch.head, BranchHeadDto::Named { name } if name == "topic"));
    assert_eq!(status.branch.upstream.as_deref(), Some("main"));
    let counts = status.branch.ahead_behind.unwrap();
    assert_eq!((counts.ahead, counts.behind), (1, 1));
    let [rename] = status.groups.staged.as_slice() else {
        panic!("expected one staged rename")
    };
    assert_eq!(rename.kind, "renamed");
    assert_eq!(rename.path.display, "renamed file.txt");
    assert_eq!(
        rename.original_path.as_ref().unwrap().display,
        "rename me.txt"
    );
    let [modified] = status.groups.unstaged.as_slice() else {
        panic!("expected one unstaged edit")
    };
    assert_eq!(modified.path, rename.path);
    assert_eq!(modified.kind, "modified");
    let [untracked] = status.groups.untracked.as_slice() else {
        panic!("expected one untracked path")
    };
    assert_eq!(untracked.display, "new file.txt");
    let [conflict] = status.groups.conflicted.as_slice() else {
        panic!("expected one conflict")
    };
    assert_eq!(conflict.path.display, "tracked.txt");
    assert_eq!(conflict.kind, "bothModified");

    git(&main, &["worktree", "unlock", "../removed repo"]);
    fs::remove_dir_all(&removed).unwrap();
    assert_code(
        worktree_status(&state, first.id.clone(), detached.path.raw.clone()),
        "worktree_missing",
    );
    let updated = list_worktrees(&state, first.id.clone()).unwrap();
    let missing = updated
        .iter()
        .find(|entry| entry.path == detached.path)
        .unwrap();
    assert!(!missing.exists_on_disk && missing.prunable.is_some());

    // A repository that is not this one is a tab of its own, and closing one handle
    // leaves the other tab alone.
    git(
        &temp.0,
        &["init", "--template=", "-b", "main", "other repo"],
    );
    let other = open_repository(&state, path_string(&temp.0.join("other repo"))).unwrap();
    assert_eq!((&*first.id, &*other.repository.id), ("r1", "r2"));
    close_repository(&state, first.id.clone()).unwrap();
    assert_code(
        list_worktrees(&state, first.id.clone()),
        "unknown_repository",
    );
    assert_code(close_repository(&state, first.id), "unknown_repository");
    assert!(list_worktrees(&state, other.repository.id).is_ok());
    assert_eq!(
        open_repository(&state, path_string(&main))
            .unwrap()
            .repository
            .id,
        "r3"
    );
}

#[test]
fn a_repository_that_is_open_answers_its_tab_instead_of_a_second_handle() {
    let temp = TempDir::new();
    let data = TempDir::new();
    let main = temp.committed_repo();
    let nested = main.join("nested dir");
    fs::create_dir(&nested).unwrap();
    let topic = temp.0.join("topic repo");
    git(&main, &["worktree", "add", "-b", "topic", "../topic repo"]);
    let state = AppState::default().with_recent(RecentStore::in_directory(&data.0));

    let opened = open_repository(&state, path_string(&main)).unwrap();
    assert_eq!(opened.outcome, OpenOutcomeDto::Opened);
    assert_eq!(&*opened.repository.id, "r1");

    // The same repository whichever folder names it: its own root, a folder below it,
    // or a linked worktree of it. The second open registers nothing and answers the
    // tab it is, as the tab was opened (`D2`).
    for path in [&main, &nested, &topic] {
        let again = open_repository(&state, path_string(path)).unwrap();
        assert_eq!(
            again.outcome,
            OpenOutcomeDto::AlreadyOpen,
            "{}",
            path.display()
        );
        assert_eq!(
            again.repository.id,
            opened.repository.id,
            "{}",
            path.display()
        );
        assert_eq!(
            again.repository.root,
            opened.repository.root,
            "{}",
            path.display()
        );
        assert!(!again.repository.is_linked_worktree, "{}", path.display());
    }
    // Nothing else was registered, and the Recent list holds the open, not each attempt.
    assert_eq!(
        list_worktrees(&state, opened.repository.id.clone())
            .unwrap()
            .len(),
        2
    );
    assert_eq!(recent_repositories(&state).len(), 1);

    // A repository that is not that one is a tab of its own, with the next id.
    git(
        &temp.0,
        &["init", "--template=", "-b", "main", "other repo"],
    );
    let other = open_repository(&state, path_string(&temp.0.join("other repo"))).unwrap();
    assert_eq!(other.outcome, OpenOutcomeDto::Opened);
    assert_eq!(
        (&*other.repository.id, &*opened.repository.id),
        ("r2", "r1")
    );
    assert_eq!(recent_repositories(&state).len(), 2);

    // Closing releases the one handle: no second one is left behind, and the other tab is untouched.
    close_repository(&state, opened.repository.id.clone()).unwrap();
    assert_code(
        list_worktrees(&state, opened.repository.id.clone()),
        "unknown_repository",
    );
    assert!(list_worktrees(&state, other.repository.id.clone()).is_ok());
    let reopened = open_repository(&state, path_string(&main)).unwrap();
    assert_eq!(reopened.outcome, OpenOutcomeDto::Opened);
    assert_ne!(reopened.repository.id, opened.repository.id);
}

/// Opens of one repository that overlap: the registration and the identity check are
/// one step, so a repository is one handle however many Opens reach it at once.
#[test]
fn concurrent_opens_of_one_repository_register_it_once() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let state = AppState::default();
    let path = path_string(&main);
    let barrier = std::sync::Barrier::new(8);
    let answers: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    open_repository(&state, path.clone()).unwrap()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect()
    });
    let opened: Vec<&str> = answers
        .iter()
        .filter(|answer| answer.outcome == OpenOutcomeDto::Opened)
        .map(|answer| &*answer.repository.id)
        .collect();
    let ids: Vec<&str> = answers
        .iter()
        .map(|answer| &*answer.repository.id)
        .collect();
    assert_eq!(opened.len(), 1, "{ids:?}");
    assert_eq!(
        ids.iter().filter(|id| **id == opened[0]).count(),
        8,
        "{ids:?}"
    );
    assert_eq!(
        list_worktrees(&state, opened[0].to_owned()).unwrap().len(),
        1
    );
}

#[test]
fn opening_a_repository_records_it_in_the_recent_list() {
    let temp = TempDir::new();
    let data = TempDir::new();
    let main = temp.committed_repo();
    git(
        &temp.0,
        &["init", "--template=", "-b", "main", "other repo"],
    );
    let other = temp.0.join("other repo");
    let state = AppState::default().with_recent(RecentStore::in_directory(&data.0));

    // Nothing opened yet: an empty list, never an error.
    assert!(recent_repositories(&state).is_empty());

    let opened = open_repository(&state, path_string(&main))
        .unwrap()
        .repository;
    let list = recent_repositories(&state);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "main repo");
    assert_eq!(list[0].path, opened.root);
    assert_eq!(list[0].environment, EnvironmentDto::Native);
    assert!(list[0].last_opened_at > 0);
    assert!(data.0.join("recent-repositories.json").is_file());

    // Opening it again is the same tab, and moves it to the top instead of adding an entry.
    let again = open_repository(&state, path_string(&main)).unwrap();
    assert_eq!(again.outcome, OpenOutcomeDto::AlreadyOpen);
    assert_eq!(recent_repositories(&state).len(), 1);

    // The most recent open comes first, and closing a tab changes nothing.
    let closed = open_repository(&state, path_string(&other))
        .unwrap()
        .repository;
    let list = recent_repositories(&state);
    assert_eq!(
        list.iter()
            .map(|entry| &entry.path.display)
            .collect::<Vec<_>>(),
        [&closed.root.display, &opened.root.display]
    );
    close_repository(&state, closed.id).unwrap();
    assert_eq!(recent_repositories(&state).len(), 2);

    // Opening an already open repository counts as opening it: it moves to the top
    // of the list too, because the list is when the repositories were last opened
    // (D13). It stays one tab, and no second handle is registered for it.
    let via_tab = open_repository(&state, path_string(&main)).unwrap();
    assert_eq!(via_tab.outcome, OpenOutcomeDto::AlreadyOpen);
    assert_eq!(via_tab.repository.id, opened.id);
    assert_eq!(
        recent_repositories(&state)
            .iter()
            .map(|entry| &entry.path.display)
            .collect::<Vec<_>>(),
        [&opened.root.display, &closed.root.display]
    );
    assert_eq!(list_worktrees(&state, opened.id.clone()).unwrap().len(), 1);
}

#[test]
fn a_recent_list_that_cannot_be_written_never_fails_an_open() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    // A file stands where the app data directory would be created.
    let blocked = temp.0.join("app data");
    fs::write(&blocked, "not a directory").unwrap();
    let state = AppState::default().with_recent(RecentStore::in_directory(&blocked));
    let _ = open_repository(&state, path_string(&main)).unwrap();
    assert!(recent_repositories(&state).is_empty());
    assert_eq!(fs::read_to_string(&blocked).unwrap(), "not a directory");
}

/// A plain UNC share keeps slice 1's strict rule: a repeated separator before the
/// share's name is not an absolute path, so Open refuses it in the same words as
/// before and never reads it natively (`T7`, `T8`).
#[test]
fn opening_a_plain_unc_path_with_a_doubled_separator_is_refused_as_before() {
    let state = AppState::default();
    for path in [
        r"\\server\\share\repo",
        r"\\server\\share",
        r"\\server\\\share\repo",
    ] {
        let refused = open_repository(&state, path.into()).unwrap_err();
        assert_eq!(refused.code, "invalid_path", "{path:?}");
        assert_eq!(
            refused.message, "Invalid path: expected an absolute Unix, drive, or UNC path",
            "{path:?}"
        );
    }
}

#[test]
fn opening_a_plain_unc_path_with_a_doubled_separator_is_refused_on_either_host() {
    for host in [Host::Linux, Host::Windows] {
        let state = AppState::default().with_host(host);
        let mut paths = vec![
            r"\\server\\share\repo",
            r"\\server\\share",
            r"\\server\\\share\repo",
            r"\\server/\share\repo",
        ];
        // A leading `//` is a UNC path's forward-slash spelling on Windows, never a
        // Unix root: the same share is refused in the same words, not with WSL advice.
        if host == Host::Windows {
            paths.extend(["//server//share/repo", "//home", "//wsl.localhost"]);
        }
        for path in paths {
            let refused = open_repository(&state, path.into()).unwrap_err();
            assert_eq!(refused.code, "invalid_path", "{host:?} {path:?}");
            assert_eq!(
                refused.message, "Invalid path: expected an absolute Unix, drive, or UNC path",
                "{host:?} {path:?}"
            );
            // The read-only check refuses the spelling without reading anything.
            if path.starts_with("//") {
                assert_eq!(
                    check_location(&state, path.into(), None).unwrap_err().code,
                    "invalid_path",
                    "{host:?} {path:?}"
                );
            }
        }
    }
}

#[test]
fn maps_validation_and_core_errors() {
    let temp = TempDir::new();
    let state = AppState::default();
    assert_code(
        open_repository(&state, path_string(&temp.0)),
        "not_a_repository",
    );
    assert_code(
        open_repository(&state, "relative/path".into()),
        "invalid_path",
    );

    git(&temp.0, &["init", "--bare", "--template=", "bare"]);
    let bare_path = temp.0.join("bare");
    let missing_git = AppState::with_service(RepositoryService::with_runner(
        GitRunner::new().with_program(temp.0.join("missing-git")),
    ));
    assert_code(
        open_repository(&missing_git, path_string(&bare_path)),
        "git_missing",
    );
    // Core trims leading whitespace, so both inputs would otherwise open the same repo.
    let path = path_string(&bare_path);
    let at_limit = format!("{}{path}", " ".repeat(4096 - path.len()));
    assert_code(
        open_repository(&state, format!(" {at_limit}")),
        "invalid_path",
    );
    let bare = open_repository(&state, at_limit).unwrap().repository;
    assert_eq!(bare.kind, "bare");
    let entries = list_worktrees(&state, bare.id.clone()).unwrap();
    let [entry] = entries.as_slice() else {
        panic!("expected one bare entry")
    };
    assert_eq!(entry.kind, "bare");
    assert!(entry.exists_on_disk && entry.is_selected_root);
    assert!(entry.head.is_none() && entry.branch.is_none());
    assert_code(
        worktree_status(&state, bare.id.clone(), entry.path.raw.clone()),
        "bare_repository_has_no_work_tree",
    );
    assert_code(
        worktree_status(&state, bare.id.clone(), "L291dHNpZGU=".into()),
        "path_outside_repository",
    );
    assert_code(
        worktree_status(&state, "r99".into(), entry.path.raw.clone()),
        "unknown_repository",
    );
    for invalid in ["".into(), "%%%=".into(), "LwA=".into(), "A".repeat(16388)] {
        assert_code(
            worktree_status(&state, bare.id.clone(), invalid),
            "invalid_path",
        );
    }
    assert_code(
        worktree_status(&state, bare.id, "L".repeat(16384)),
        "path_outside_repository",
    );
}

#[test]
fn a_location_check_answers_every_native_state_without_opening_anything() {
    let temp = TempDir::new();
    let data = TempDir::new();
    let main = temp.committed_repo();
    let nested = main.join("nested dir");
    fs::create_dir(&nested).unwrap();
    let topic = temp.0.join("topic repo");
    let topic_nested = topic.join("nested dir");
    git(&main, &["worktree", "add", "-b", "topic", "../topic repo"]);
    fs::create_dir(&topic_nested).unwrap();
    git(&temp.0, &["init", "--template=", "--bare", "bare.git"]);
    let bare = temp.0.join("bare.git");
    let state = AppState::default().with_recent(RecentStore::in_directory(&data.0));

    let ready = check_location(&state, path_string(&main), None).unwrap();
    assert_eq!(ready.state, LocationCheckStateDto::Ready);
    assert_eq!(ready.environment, EnvironmentDto::Native);
    assert!(ready.root.is_some());
    assert!(ready.repository_id.is_none());
    assert!(ready.warnings.is_empty());
    // Nothing was opened and nothing was recorded: a check never changes what is open.
    assert_code(list_worktrees(&state, "r1".into()), "unknown_repository");
    assert!(recent_repositories(&state).is_empty());

    // A folder below the root resolves to it (the fixture's path has a space).
    let subfolder = check_location(&state, path_string(&nested), None).unwrap();
    assert_eq!(subfolder.state, LocationCheckStateDto::Subfolder);
    assert_eq!(subfolder.root, ready.root);

    // A linked worktree's own folder is its root, and a folder inside it is a subfolder of it.
    let worktree = check_location(&state, path_string(&topic), None).unwrap();
    assert_eq!(worktree.state, LocationCheckStateDto::Worktree);
    assert_ne!(worktree.root, ready.root);
    let inside = check_location(&state, path_string(&topic_nested), None).unwrap();
    assert_eq!(inside.state, LocationCheckStateDto::Subfolder);
    assert_eq!(inside.root, worktree.root);

    // A bare repository is a repository to open.
    let bare_check = check_location(&state, path_string(&bare), None).unwrap();
    assert_eq!(bare_check.state, LocationCheckStateDto::Ready);

    // A folder that is not a repository, and a folder that is not there.
    let not_repository = check_location(&state, path_string(&temp.0), None).unwrap();
    assert_eq!(not_repository.state, LocationCheckStateDto::NotARepository);
    assert!(not_repository.root.is_none() && not_repository.repository_id.is_none());
    let missing = check_location(&state, path_string(&temp.0.join("gone")), None).unwrap();
    assert_eq!(missing.state, LocationCheckStateDto::MissingFolder);
    assert!(missing.root.is_none() && missing.warnings.is_empty());

    // Open's own rules are unchanged: a malformed path is an error, not a state.
    assert_code(
        check_location(&state, "relative/path".into(), None),
        "invalid_path",
    );
    let long = format!("{}{}", "a/".repeat(2048), "a".repeat(4096));
    assert_code(check_location(&state, long, None), "invalid_path");

    // Once a repository is open, its folders answer `alreadyOpen` with that id:
    // one repository is one handle, whichever worktree the path names (D2).
    let opened = open_repository(&state, path_string(&main))
        .unwrap()
        .repository;
    assert_eq!(ready.root.as_ref(), Some(&opened.root));
    for (path, expected) in [
        (path_string(&main), &ready),
        (path_string(&nested), &subfolder),
        (path_string(&topic), &worktree),
        (path_string(&topic_nested), &inside),
    ] {
        let again = check_location(&state, path.clone(), None).unwrap();
        assert_eq!(again.state, LocationCheckStateDto::AlreadyOpen, "{path}");
        assert_eq!(again.repository_id.as_deref(), Some(&*opened.id), "{path}");
        assert_eq!(again.root, expected.root, "{path}");
    }
    // Another repository is not the open one, and checking it opens nothing.
    assert_eq!(
        check_location(&state, path_string(&bare), None)
            .unwrap()
            .state,
        LocationCheckStateDto::Ready
    );
    assert_code(list_worktrees(&state, "r2".into()), "unknown_repository");
    assert_eq!(recent_repositories(&state).len(), 1);
}

#[test]
fn windows_native_clone_preview_distinguishes_nonempty_and_empty_plain_folders() {
    let temp = TempDir::new();
    let state = AppState::default()
        .with_host(Host::Windows)
        .with_recent(RecentStore::in_directory(temp.0.join("app data")));
    let empty = temp.0.join("empty");
    let notempty = temp.0.join("notempty");
    fs::create_dir(&empty).unwrap();
    fs::create_dir(&notempty).unwrap();
    let keep = notempty.join("keep.txt");
    fs::write(&keep, b"keep me\r\n").unwrap();

    let open_answer =
        serde_json::json!({ "state": "notARepository", "environment": { "kind": "native" } });
    let clone_answer = check_location(
        &state,
        path_for_windows_host(&notempty),
        Some("https://git.example.test/owner/repo.git".into()),
    )
    .unwrap();
    let open = check_location(&state, path_for_windows_host(&notempty), None).unwrap();
    assert_eq!(serde_json::to_value(open).unwrap(), open_answer);
    let empty = check_location(
        &state,
        path_for_windows_host(&empty),
        Some("https://git.example.test/owner/repo.git".into()),
    )
    .unwrap();
    assert_eq!(serde_json::to_value(empty).unwrap(), open_answer);
    assert_eq!(fs::read(&keep).unwrap(), b"keep me\r\n");
    assert_eq!(fs::read_dir(&notempty).unwrap().count(), 1);
    assert_code(list_worktrees(&state, "r1".into()), "unknown_repository");
    assert!(recent_repositories(&state).is_empty());
    assert_eq!(
        serde_json::to_value(clone_answer).unwrap(),
        serde_json::json!({
            "state": "notARepository", "environment": { "kind": "native" }, "destinationNotEmpty": true
        })
    );
}

#[test]
fn windows_native_open_names_the_owning_repository_but_selects_the_linked_worktree() {
    let temp = TempDir::new();
    let state = AppState::default()
        .with_host(Host::Windows)
        .with_recent(RecentStore::in_directory(temp.0.join("app data")));
    let main = temp.committed_repo();
    let topic = temp.0.join("repo-wt");
    git(&main, &["worktree", "add", "-b", "topic", "../repo-wt"]);
    let before = git_output(&main, &["worktree", "list", "--porcelain"]);

    let primary = check_location(&state, path_for_windows_host(&main), None).unwrap();
    let linked = check_location(&state, path_for_windows_host(&topic), None).unwrap();
    assert_eq!(linked.state, LocationCheckStateDto::Worktree);
    assert_eq!(linked.environment, EnvironmentDto::Native);
    assert!(linked.repository_id.is_none());
    assert_ne!(linked.root, primary.root);
    assert_code(list_worktrees(&state, "r1".into()), "unknown_repository");
    assert!(recent_repositories(&state).is_empty());

    let opened = open_repository(&state, path_for_windows_host(&topic))
        .unwrap()
        .repository;
    assert_eq!(linked.root.as_ref(), Some(&opened.root));
    let worktrees = list_worktrees(&state, opened.id).unwrap();
    let selected: Vec<_> = worktrees
        .iter()
        .filter(|item| item.is_selected_root)
        .collect();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].path, opened.root);
    let after = git_output(&main, &["worktree", "list", "--porcelain"]);
    assert!(before.status.success());
    assert_eq!(
        (after.status, after.stdout, after.stderr),
        (before.status, before.stdout, before.stderr)
    );

    assert_eq!(
        serde_json::to_value(linked).unwrap()["worktreeRepositoryRoot"],
        serde_json::to_value(primary.root.unwrap()).unwrap()
    );
}

#[test]
fn a_clone_destination_that_already_holds_that_clone_answers_already_cloned() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    git(
        &main,
        &[
            "remote",
            "add",
            "origin",
            "https://git.example.test/owner/evolgit.git",
        ],
    );
    let state = AppState::default();
    let path = path_string(&main);

    // Open's call carries no URL, so nothing about remotes is read and the answer is the one it has always given: the
    // same bytes as the state it answers with no clone asked about (T14).
    let ready = check_location(&state, path.clone(), None).unwrap();
    let expected = LocationCheckDto::found(
        LocationCheckStateDto::Ready,
        EnvironmentDto::Native,
        ready.root.clone().unwrap(),
        Vec::new(),
    );
    assert_eq!(
        serde_json::to_vec(&ready).unwrap(),
        serde_json::to_vec(&expected).unwrap()
    );

    // The Clone dialog's URL names the clone already there, however the `.git` and the slashes are spelled.
    for url in [
        "https://git.example.test/owner/evolgit.git",
        "https://git.example.test/owner/evolgit",
        "  https://git.example.test/owner/evolgit/  ",
    ] {
        let checked = check_location(&state, path.clone(), Some(url.into())).unwrap();
        assert_eq!(checked.state, LocationCheckStateDto::AlreadyCloned, "{url}");
        assert_eq!(checked.root, ready.root, "{url}");
        assert!(
            checked.repository_id.is_none() && checked.warnings.is_empty(),
            "{url}"
        );
    }

    // Another repository, the same path over another transport, the `ssh://` spelling of an scp-like URL and another
    // case do not match: only the exact URL, trimmed, names the clone that is there.
    for url in [
        "https://git.example.test/owner/other.git",
        "git@git.example.test:owner/evolgit.git",
        "ssh://git.example.test/owner/evolgit.git",
        "https://git.example.test/OWNER/evolgit.git",
    ] {
        let checked = check_location(&state, path.clone(), Some(url.into())).unwrap();
        assert_eq!(checked.state, LocationCheckStateDto::Ready, "{url}");
    }

    // A folder below the root is not the destination of a clone, and a repository without an `origin` is no clone.
    let nested = main.join("nested");
    fs::create_dir(&nested).unwrap();
    assert_eq!(
        check_location(
            &state,
            path_string(&nested),
            Some("https://git.example.test/owner/evolgit.git".into()),
        )
        .unwrap()
        .state,
        LocationCheckStateDto::Subfolder
    );
    let no_origin = temp.0.join("no-origin");
    fs::create_dir(&no_origin).unwrap();
    git(&no_origin, &["init", "--template="]);
    assert_eq!(
        check_location(
            &state,
            path_string(&no_origin),
            Some("https://git.example.test/owner/evolgit.git".into()),
        )
        .unwrap()
        .state,
        LocationCheckStateDto::Ready
    );

    // A clone that is already open is still the clone it holds: the board's button reads Open either way.
    open_repository(&state, path.clone()).unwrap();
    let checked = check_location(
        &state,
        path,
        Some("https://git.example.test/owner/evolgit.git".into()),
    )
    .unwrap();
    assert_eq!(checked.state, LocationCheckStateDto::AlreadyCloned);
    assert!(checked.repository_id.is_none());
}

// The clone rule names a clone destination, and neither a linked worktree root nor a bare repository is one: both keep
// the answer they have always had, even when their `origin` is that URL (F1).
#[test]
fn a_clone_url_never_matches_a_worktree_folder_or_a_bare_repository() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let url = "https://git.example.test/owner/evolgit.git";
    git(&main, &["remote", "add", "origin", url]);
    let topic = temp.0.join("topic");
    git(
        &main,
        &["worktree", "add", "-q", &path_string(&topic), "-b", "topic"],
    );
    let bare = temp.0.join("bare.git");
    fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare"]);
    git(&bare, &["remote", "add", "origin", url]);
    let state = AppState::default();
    assert_eq!(
        check_location(&state, path_string(&topic), Some(url.into()))
            .unwrap()
            .state,
        LocationCheckStateDto::Worktree
    );
    assert_eq!(
        check_location(&state, path_string(&bare), Some(url.into()))
            .unwrap()
            .state,
        LocationCheckStateDto::Ready
    );
}

// A clone's URL may carry credentials, and no answer may echo them back (F1): the check only says what is there.
#[test]
fn a_remote_with_credentials_is_never_echoed() {
    let temp = TempDir::new();
    let repo = temp.committed_repo();
    git(
        &repo,
        &[
            "config",
            "remote.origin.url",
            "https://user:s3cr3t@git.example.test/owner/evolgit.git",
        ],
    );
    let state = AppState::default();
    let checked = check_location(
        &state,
        path_string(&repo),
        Some("https://git.example.test/owner/evolgit.git".into()),
    )
    .unwrap();
    assert_eq!(checked.state, LocationCheckStateDto::Ready);
    assert!(!serde_json::to_string(&checked).unwrap().contains("s3cr3t"));
}

// A `/mnt/c` path is a Linux absolute path: on Windows it is not a path the host can check.
#[cfg(not(windows))]
#[test]
fn a_location_check_of_a_windows_mount_carries_the_slow_path_warning() {
    let state = AppState::default();
    let checked = check_location(&state, "/mnt/c/Users/user/evolgit".into(), None).unwrap();
    assert_eq!(checked.environment, EnvironmentDto::Native);
    assert!(
        matches!(checked.warnings.as_slice(), [WarningDto::SlowWindowsMount]),
        "{checked:?}"
    );
    // This machine has no /mnt/c; where one exists the state is whatever is there.
    if !Path::new("/mnt/c").exists() {
        assert_eq!(checked.state, LocationCheckStateDto::MissingFolder);
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_worktree_path_round_trips_through_ipc() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let temp = TempDir::new();
    let main = temp.committed_repo();
    let name = OsStr::from_bytes(b"non-utf8-\xff");
    let path = fs::canonicalize(&temp.0).unwrap().join(name);
    let output = git_command(&main)
        .args(["worktree", "add", "--detach"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let state = AppState::default();
    let repo = open_repository(&state, path_string(&main))
        .unwrap()
        .repository;
    let entries = list_worktrees(&state, repo.id.clone()).unwrap();
    let entry = entries.iter().find(|entry| entry.detached).unwrap();
    assert_eq!(entry.path.display, path.to_string_lossy());
    assert_eq!(
        base64::decode(&entry.path.raw).unwrap(),
        path.as_os_str().as_bytes()
    );
    assert_eq!(
        worktree_status(&state, repo.id, entry.path.raw.clone())
            .unwrap()
            .worktree,
        *entry
    );
}

#[test]
fn shell_only_allows_the_listed_app_commands_and_folder_open() {
    let capability: serde_json::Value =
        serde_json::from_str(include_str!("../../capabilities/default.json")).unwrap();
    assert_eq!(capability["windows"], serde_json::json!(["main"]));
    assert_eq!(
        capability["permissions"],
        serde_json::json!([
            "allow-open-repository",
            "allow-check-location",
            "allow-list-worktrees",
            "allow-worktree-status",
            "allow-worktree-diff",
            "allow-worktree-stage",
            "allow-worktree-discard-preview",
            "allow-worktree-discard",
            "allow-close-repository",
            "allow-recent-repositories",
            "allow-list-environments",
            "allow-rescan-environments",
            "allow-enable-environment",
            "allow-install-agent",
            "allow-disable-environment",
            "allow-commit-context",
            "allow-commit-preview",
            "allow-commit",
            "allow-cancel-commit",
            "allow-clone",
            "allow-cancel-clone",
            "allow-accept-host-key",
            "dialog:allow-open",
        ])
    );
    assert!(capability.get("remote").is_none());

    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    assert_eq!(config["app"]["withGlobalTauri"], false);
    // The main window is created in `lib.rs`, so that the WebView's own accelerator keys (print, find, reload...)
    // are off in release builds only; a debug build keeps them (F12 opens DevTools). The config must neither
    // switch them off for every build nor create the window by itself. It must not touch zoom either: with
    // `zoomHotkeysEnabled` unset Tauri passes false to WebView2's IsZoomControlEnabled, as before.
    let window = &config["app"]["windows"][0];
    assert_eq!(window["label"], "main");
    assert_eq!(window["create"], false);
    assert!(window.get("browserAcceleratorKeys").is_none());
    assert!(window.get("zoomHotkeysEnabled").is_none());
    assert_eq!(crate::browser_accelerator_keys(), cfg!(debug_assertions));
    // The UI keeps its DevTools keys in the same debug builds: the script that flags them is the one `main.ts` reads.
    assert!(crate::DEBUG_BUILD_SCRIPT.contains("__EVOLGIT_DEBUG__"));
    assert!(include_str!("../../../ui/src/main.ts").contains("__EVOLGIT_DEBUG__"));
    assert!(config.get("plugins").is_none());
    let csp = config["app"]["security"]["csp"].as_str().unwrap();
    for required in [
        "default-src 'self'",
        "script-src 'self'",
        "style-src 'self'",
    ] {
        assert!(csp.split("; ").any(|directive| directive == required));
    }
    for forbidden in ["unsafe-eval", "unsafe-inline", "*"] {
        assert!(!csp.contains(forbidden), "CSP contains {forbidden}");
    }
}

#[test]
fn setup_builds_the_windows_tauri_does_not_create() {
    let window = |label: &str| tauri::utils::config::WindowConfig {
        label: label.into(),
        create: label.starts_with("auto"),
        ..Default::default()
    };
    let windows = [window("main"), window("auto"), window("second")];
    let built: Vec<_> = crate::manual_windows(&windows).map(|w| &*w.label).collect();
    assert_eq!(built, ["main", "second"]);
}

/// WSL routing. The "distribution" is a fake launcher; one of them `exec`s the
/// real `evolgit-agent` on this machine, so the repositories are Linux paths
/// reached through a `\\wsl.localhost\...` location. This is NOT WSL proof.
#[cfg(unix)]
pub(super) mod wsl {
    use std::time::Duration;

    use super::*;

    pub(in crate::ipc) fn agent_binary() -> PathBuf {
        // Built through this test run's own cargo and target directory, once, so
        // that no earlier build decides the result.
        static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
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
                    .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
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

    fn client(launcher: Launcher) -> AgentClient {
        AgentClient::new(launcher).with_timeouts(Duration::from_secs(10), Duration::from_secs(10))
    }

    pub(in crate::ipc) fn real_agent() -> AgentClient {
        client(Launcher::new(agent_binary(), ["--stdio"]))
    }

    /// The real agent with the user's and the system's Git configuration out of
    /// its way (the identity is whatever the repository sets), launched by a script
    /// that records its pid in `temp/agent.pid` (`exec` keeps it).
    pub(in crate::ipc) fn isolated_agent(temp: &TempDir) -> AgentClient {
        let script = temp.0.join("launch-agent.sh");
        fs::write(
            &script,
            "echo $$ > \"$1\"\nexport GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1\nexec \"$2\" --stdio\n",
        )
        .unwrap();
        client(Launcher::new(
            "/bin/sh",
            [script, temp.0.join("agent.pid"), agent_binary()],
        ))
    }

    /// A launcher that runs `body` under `/bin/sh`; the script is an argument,
    /// never executed directly.
    fn script(temp: &TempDir, body: &str) -> AgentClient {
        let path = temp.0.join("fake-wsl.sh");
        fs::write(&path, body).unwrap();
        client(Launcher::new("/bin/sh", [path]))
    }

    pub(in crate::ipc) fn unc(host: &str, distro: &str, path: &Path) -> String {
        format!(r"\\{host}\{distro}{}", path_string(path).replace('/', r"\"))
    }

    pub(in crate::ipc) fn debian(client: AgentClient) -> AppState {
        let agents = WslAgents::default();
        agents.enable("Debian", client);
        AppState::default().with_wsl_agents(agents)
    }

    #[test]
    fn an_enabled_distribution_serves_its_repositories_through_the_agent() {
        let temp = TempDir::new();
        let main = temp.committed_repo();
        fs::write(main.join("tracked.txt"), "dirty\n").unwrap();
        let state = debian(real_agent());

        let native = open_repository(&state, path_string(&main))
            .unwrap()
            .repository;
        let via_agent = open_repository(&state, unc("wsl.localhost", "Debian", &main))
            .unwrap()
            .repository;
        // Ids are the app's own, not the agent's (which would also be "r1").
        assert_eq!((&*native.id, &*via_agent.id), ("r1", "r2"));
        assert_eq!(via_agent.root, native.root);
        assert_eq!(via_agent.common_dir, native.common_dir);
        // The slow-path note is gone once the agent serves the path (D8).
        assert!(matches!(via_agent.location, LocationDto::Native));
        assert!(via_agent.warnings.is_empty());

        let native_entries = list_worktrees(&state, native.id.clone()).unwrap();
        let agent_entries = list_worktrees(&state, via_agent.id.clone()).unwrap();
        assert_eq!(agent_entries, native_entries);
        let raw = agent_entries[0].path.raw.clone();
        let native_status = worktree_status(&state, native.id.clone(), raw.clone()).unwrap();
        let agent_status = worktree_status(&state, via_agent.id.clone(), raw).unwrap();
        assert_eq!(
            serde_json::to_value(&agent_status).unwrap(),
            serde_json::to_value(&native_status).unwrap()
        );
        assert_eq!(agent_status.groups.unstaged.len(), 1);

        // The same repository through the same distribution is the same tab, whatever
        // the spelling of the share and of the distribution: the second open answers it
        // and registers no handle, so the native tab and this one stay open together (T4).
        let again = open_repository(&state, unc("wsl$", "debian", &main)).unwrap();
        assert_eq!(again.outcome, OpenOutcomeDto::AlreadyOpen);
        assert_eq!(again.repository.id, via_agent.id);

        close_repository(&state, via_agent.id.clone()).unwrap();
        assert_code(
            list_worktrees(&state, via_agent.id.clone()),
            "unknown_repository",
        );
        assert_code(close_repository(&state, via_agent.id), "unknown_repository");
        // Closing the distribution's tab left the native one alone.
        assert!(list_worktrees(&state, native.id).is_ok());
    }

    #[test]
    fn core_errors_from_the_agent_keep_their_codes() {
        let temp = TempDir::new();
        let state = debian(real_agent());
        assert_code(
            open_repository(&state, unc("wsl.localhost", "Debian", &temp.0)),
            "not_a_repository",
        );
        assert_code(
            open_repository(&state, unc("wsl.localhost", "Debian", &temp.0.join("nope"))),
            "invalid_path",
        );
    }

    /// A repository on a WSL distribution that is not enabled has no agent, and no
    /// host Git reads it instead: Open refuses it on both hosts, and the refusal
    /// comes before any native read (`S2`, slice 2 `D8`, `O3`).
    #[test]
    fn an_open_of_a_distribution_that_is_not_enabled_is_refused_before_any_read() {
        let temp = TempDir::new();
        let main = temp.committed_repo();
        let launched = temp.0.join("launched");
        let git_ran = temp.0.join("git-ran");
        let git_program = temp.0.join("git-marker");
        scripts::write_executable(&git_program, &format!("touch '{}'", git_ran.display()));
        let state = |host: Host| {
            let agents = WslAgents::default();
            agents.enable(
                "Debian",
                script(&temp, &format!("touch '{}'\n", launched.display())),
            );
            AppState::with_service(RepositoryService::with_runner(
                GitRunner::new().with_program(git_program.clone()),
            ))
            .with_wsl_agents(agents)
            .with_host(host)
        };
        let linux_path = path_string(&main);
        for (host, paths) in [
            (
                Host::Linux,
                vec![
                    unc("wsl.localhost", "Ubuntu", &main),
                    unc("wsl$", "Ubuntu", &main),
                ],
            ),
            (
                Host::Windows,
                vec![
                    unc("wsl.localhost", "Ubuntu", &main),
                    unc("wsl$", "Ubuntu", &main),
                    format!(r"\\wsl.localhost\\Ubuntu{linux_path}"),
                    format!("//wsl.localhost//Ubuntu{linux_path}"),
                ],
            ),
        ] {
            let state = state(host);
            for path in paths {
                // An existing repository behind that path does not matter: the
                // distribution decides, and nothing reads the path to find out.
                assert_code(
                    open_repository(&state, path.clone()),
                    "wsl_commit_unavailable",
                );
                // A check of the same path answers its own state and reads nothing either.
                assert_eq!(
                    check_location(&state, path.clone(), None).unwrap().state,
                    LocationCheckStateDto::DistributionNotEnabled,
                    "{path}"
                );
            }
        }
        assert!(!launched.exists(), "the agent was launched");
        assert!(!git_ran.exists(), "the host's Git ran");
    }

    #[test]
    fn ids_of_a_previous_agent_process_never_reach_the_new_one() {
        let alpha_dir = TempDir::new();
        let beta_dir = TempDir::new();
        let alpha = alpha_dir.committed_repo();
        let beta = beta_dir.committed_repo();
        let pid = alpha_dir.0.join("agent.pid");
        let launcher = alpha_dir.0.join("launch.sh");
        // `exec` keeps the pid: the file names the agent process itself.
        fs::write(&launcher, "echo $$ > \"$1\"\nexec \"$2\" --stdio\n").unwrap();
        let agent = AgentClient::new(Launcher::new(
            "/bin/sh",
            [
                launcher.into_os_string(),
                pid.clone().into_os_string(),
                agent_binary().into_os_string(),
            ],
        ))
        .with_timeouts(Duration::from_secs(10), Duration::from_secs(10))
        .with_backoff(Duration::from_millis(20), Duration::from_millis(100));
        let state = debian(agent);

        let first = open_repository(&state, unc("wsl.localhost", "Debian", &alpha))
            .unwrap()
            .repository;
        assert!(list_worktrees(&state, first.id.clone()).is_ok());
        let status = Command::new("kill")
            .arg("-9")
            .arg(fs::read_to_string(&pid).unwrap().trim())
            .status()
            .unwrap();
        assert!(status.success());
        std::thread::sleep(Duration::from_millis(100));
        // The agent died: its repositories are gone, and nothing restarts for them.
        assert_code(
            list_worktrees(&state, first.id.clone()),
            "unknown_repository",
        );
        std::thread::sleep(Duration::from_millis(200));

        // The new agent numbers its repositories from r1 again, like the old one.
        let second = open_repository(&state, unc("wsl.localhost", "Debian", &beta))
            .unwrap()
            .repository;
        assert_ne!(second.id, first.id);
        assert_code(
            list_worktrees(&state, first.id.clone()),
            "unknown_repository",
        );
        assert_code(
            worktree_status(&state, first.id.clone(), second.root.raw.clone()),
            "unknown_repository",
        );
        // Closing the stale id must leave the new process's repository alone.
        close_repository(&state, first.id).unwrap();
        let trees = list_worktrees(&state, second.id).unwrap();
        assert_eq!(trees[0].path, second.root);
    }

    #[test]
    fn one_distribution_cannot_get_two_clients_by_spelling() {
        let temp = TempDir::new();
        let agents = WslAgents::default();
        agents.enable("Debian", script(&temp, ""));
        agents.enable("debian", script(&temp, ""));
        assert_eq!(agents.enabled().len(), 1);
        assert!(agents.get("DEBIAN").is_some());
    }

    fn windows(client: AgentClient) -> AppState {
        debian(client).with_host(Host::Windows)
    }

    #[test]
    fn a_windows_host_refuses_bare_linux_paths_and_never_starts_the_agent() {
        let temp = TempDir::new();
        let main = temp.committed_repo();
        let launched = temp.0.join("launched");
        let state = windows(script(&temp, &format!("touch '{}'\n", launched.display())));
        // Even a path that exists and is a repository: the host decides.
        for path in [
            path_string(&main),
            "/home/user/dev/sample-repo".into(),
            "/mnt/c/Users/user/evolGit".into(),
            " '/home/u/with space' ".into(),
        ] {
            let error = open_repository(&state, path.clone()).unwrap_err();
            assert_eq!(error.code, "linux_path_on_windows", "{path}");
            assert!(
                error.message.contains(r"\\wsl.localhost\<distro>\"),
                "{}",
                error.message
            );
        }
        assert!(!launched.exists(), "the agent was launched");
    }

    #[test]
    fn a_linux_host_keeps_bare_paths_native() {
        let temp = TempDir::new();
        let main = temp.committed_repo();
        let launched = temp.0.join("launched");
        let state = debian(script(&temp, &format!("touch '{}'\n", launched.display())))
            .with_host(Host::Linux);
        let opened = open_repository(&state, path_string(&main))
            .unwrap()
            .repository;
        assert_eq!(opened.root.display, path_string(&main));
        assert_code(
            open_repository(&state, "/evolgit-no-such-directory".into()),
            "invalid_path",
        );
        assert!(!launched.exists(), "the agent was launched");
    }

    #[test]
    fn a_windows_mount_behind_wsl_unc_reaches_the_agent_with_its_linux_path_and_warning() {
        let temp = TempDir::new();
        let log = temp.0.join("request.json");
        let result = temp.0.join("result.json");
        let mut dto: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/ipc/repository-main.json"
        ))
        .unwrap();
        dto["warnings"] = serde_json::json!([{ "code": "slow_windows_mount" }]);
        fs::write(&result, dto.to_string()).unwrap();
        let reply = r#"printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n'"#;
        let id = r#"$(printf '%s' "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')"#;
        let body = format!(
            "read -r line\n{reply} \"{id}\" '{{\"agentVersion\":\"0\",\"protocolVersion\":5}}'\n\
             read -r line\nprintf '%s\\n' \"$line\" > '{log}'\n{reply} \"{id}\" \"$(cat '{result}')\"\n\
             read -r line\n",
            log = log.display(),
            result = result.display(),
        );
        let state = windows(script(&temp, &body));
        let opened = open_repository(
            &state,
            r"\\wsl.localhost\Debian\mnt\c\Users\user\evolGit".into(),
        )
        .unwrap()
        .repository;
        let request: serde_json::Value =
            serde_json::from_str(fs::read_to_string(&log).unwrap().trim()).unwrap();
        assert_eq!(request["method"], "open_repository");
        assert_eq!(
            request["params"],
            serde_json::json!({ "path": "/mnt/c/Users/user/evolGit" })
        );
        assert!(matches!(
            opened.warnings.as_slice(),
            [WarningDto::SlowWindowsMount]
        ));
        assert!(matches!(opened.location, LocationDto::Native));
    }

    #[test]
    fn transport_failures_surface_with_their_code_and_never_fall_back_to_native() {
        let temp = TempDir::new();
        let main = temp.committed_repo();
        let state = debian(script(
            &temp,
            "echo 'There is no distribution with the supplied name.' >&2\nexit 1\n",
        ));
        assert_code(
            open_repository(&state, unc("wsl.localhost", "Debian", &main)),
            "distro_not_found",
        );
    }

    #[test]
    fn a_response_too_large_fails_only_that_request_and_keeps_the_other_repositories() {
        let temp = TempDir::new();
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ipc/repository-wsl.json");
        // Two repositories (their common directories differ), so the agent hands out two
        // handles and the app keeps two tabs.
        let open_result = |name: &str, id: &str, common: &str, raw: &str| {
            let mut dto: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&fixture).unwrap()).unwrap();
            dto["id"] = serde_json::json!(id);
            dto["commonDir"] = serde_json::json!({ "display": common, "raw": raw });
            let path = temp.0.join(name);
            fs::write(&path, dto.to_string()).unwrap();
            path
        };
        let first_result = open_result(
            "first.json",
            "r1",
            "/home/u/repo/main/.git",
            "L2hvbWUvdS9yZXBvL21haW4vLmdpdA==",
        );
        let second_result = open_result(
            "second.json",
            "r2",
            "/home/u/repo/other/.git",
            "L2hvbWUvdS9yZXBvL290aGVyLy5naXQ=",
        );
        // The agent answers only for the handles it opened, and refuses a status whose
        // reply would not fit in a line, as the real agent does.
        let script_body = format!(
            r#"rid() {{ printf '%s' "$1" | sed 's/.*"id":\([0-9][0-9]*\).*/\1/'; }}
reply() {{ printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$1" "$2"; }}
n=0
while read -r line; do
  id="$(rid "$line")"
  case "$line" in
    *hello*) reply "$id" '{{"agentVersion":"0.0.0","protocolVersion":5}}' ;;
    *open_repository*)
      n=$((n + 1))
      if [ "$n" = 1 ]; then reply "$id" "$(tr -d '\n' < '{first}')"; else reply "$id" "$(tr -d '\n' < '{second}')"; fi ;;
    *close_repository*) reply "$id" 'null' ;;
    *'"repositoryId":"r1"'*|*'"repositoryId":"r2"'*)
      case "$line" in
        *worktree_status*) printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"The response is larger than the 33554432 byte limit of one line","data":{{"code":"response_too_large"}}}}}}\n' "$id" ;;
        *) reply "$id" '[]' ;;
      esac ;;
    *) printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"unknown repository","data":{{"code":"unknown_repository"}}}}}}\n' "$id" ;;
  esac
done
"#,
            first = first_result.display(),
            second = second_result.display(),
        );
        let state = debian(script(&temp, &script_body));
        let main = temp.committed_repo();
        let first = open_repository(&state, unc("wsl.localhost", "Debian", &main))
            .unwrap()
            .repository;
        let second = open_repository(&state, unc("wsl.localhost", "Debian", &temp.0))
            .unwrap()
            .repository;
        assert_ne!(first.id, second.id);
        assert_ne!(first.common_dir, second.common_dir);

        assert_code(
            worktree_status(&state, first.id.clone(), first.root.raw.clone()),
            "response_too_large",
        );
        // The session and every handle survived.
        assert!(list_worktrees(&state, first.id).unwrap().is_empty());
        assert!(list_worktrees(&state, second.id.clone())
            .unwrap()
            .is_empty());
        assert_code(
            worktree_status(&state, second.id.clone(), second.root.raw.clone()),
            "response_too_large",
        );
        assert!(list_worktrees(&state, second.id).unwrap().is_empty());
    }

    #[test]
    fn a_location_check_through_the_agent_answers_the_same_states_and_leaves_no_handle() {
        let temp = TempDir::new();
        let main = temp.committed_repo();
        let nested = main.join("nested dir");
        fs::create_dir(&nested).unwrap();
        let topic = temp.0.join("topic repo");
        git(&main, &["worktree", "add", "-b", "topic", "../topic repo"]);
        let state = debian(real_agent());
        let of = |path: &Path| unc("wsl.localhost", "Debian", path);

        let ready = check_location(&state, of(&main), None).unwrap();
        assert_eq!(ready.state, LocationCheckStateDto::Ready);
        assert_eq!(
            ready.environment,
            EnvironmentDto::Wsl {
                distro: "Debian".into()
            }
        );
        assert!(ready.repository_id.is_none() && ready.warnings.is_empty());

        // A clone URL is answered on the native route only (T14): the agent's read-only probes report no remote, so a
        // destination in a distribution stays the repository the agent found, and the host reads nothing instead.
        let with_url = check_location(
            &state,
            of(&main),
            Some("https://git.example.test/owner/evolgit.git".into()),
        )
        .unwrap();
        assert_eq!(with_url.state, LocationCheckStateDto::Ready);
        assert_eq!(with_url.root, ready.root);

        let subfolder = check_location(&state, of(&nested), None).unwrap();
        assert_eq!(subfolder.state, LocationCheckStateDto::Subfolder);
        assert_eq!(subfolder.root, ready.root);

        let worktree = check_location(&state, of(&topic), None).unwrap();
        assert_eq!(worktree.state, LocationCheckStateDto::Worktree);
        assert_ne!(worktree.root, ready.root);

        // The agent answers `invalid_path` for a folder that is not there, which the
        // check reports as such instead of failing.
        assert_eq!(
            check_location(&state, of(&temp.0), None).unwrap().state,
            LocationCheckStateDto::NotARepository
        );
        assert_eq!(
            check_location(&state, of(&temp.0.join("gone")), None)
                .unwrap()
                .state,
            LocationCheckStateDto::MissingFolder
        );
        // A file is not a missing folder: the native check answers `not_a_repository` for
        // one, and the agent's own read probe lets this route answer the same (R3-002).
        let file = temp.0.join("not a repository.txt");
        fs::write(&file, "hello\n").unwrap();
        assert_eq!(
            check_location(&state, of(&file), None).unwrap().state,
            LocationCheckStateDto::NotARepository
        );

        // The checks registered nothing: the first Open gets the first id, and a
        // check of the open repository goes to it.
        let opened = open_repository(&state, of(&main)).unwrap().repository;
        assert_eq!(&*opened.id, "r1");
        assert_eq!(ready.root.as_ref(), Some(&opened.root));
        let again = check_location(&state, of(&nested), None).unwrap();
        assert_eq!(again.state, LocationCheckStateDto::AlreadyOpen);
        assert_eq!(again.repository_id.as_deref(), Some(&*opened.id));
        assert_eq!(again.root, ready.root);
    }

    /// A distribution path with a doubled separator after the host is the same
    /// location: Open and the location check both reach that distribution's agent,
    /// and a clone's destination is its parent, so the routes agree (`T7`, `T8`).
    /// The `//wsl.localhost//Debian/…` spelling reaches a distribution only on a
    /// Windows host, so the host is injected for it (`O4`).
    #[test]
    fn a_doubled_separator_after_the_host_reaches_the_same_distribution() {
        let temp = TempDir::new();
        let main = temp.committed_repo();
        let canonical = unc("wsl.localhost", "Debian", &main);
        let doubled = canonical.replacen(r"\\wsl.localhost\", r"\\wsl.localhost\\", 1);
        let mixed = format!(r"\\wsl.localhost\/Debian{}", path_string(&main));
        let slashes = format!("//wsl.localhost//Debian{}", path_string(&main));

        for (host, spellings) in [
            (Host::Linux, vec![doubled.clone(), mixed.clone()]),
            (
                Host::Windows,
                vec![doubled.clone(), mixed.clone(), slashes.clone()],
            ),
        ] {
            let state = debian(real_agent()).with_host(host);
            let opened = open_repository(&state, canonical.clone())
                .unwrap()
                .repository;
            for spelling in spellings {
                let checked = check_location(&state, spelling.clone(), None).unwrap();
                assert_eq!(
                    checked.state,
                    LocationCheckStateDto::AlreadyOpen,
                    "{host:?} {spelling}"
                );
                assert_eq!(
                    checked.environment,
                    EnvironmentDto::Wsl {
                        distro: "Debian".into()
                    },
                    "{spelling}"
                );
                assert_eq!(
                    checked.repository_id.as_deref(),
                    Some(&*opened.id),
                    "{spelling}"
                );
                let again = open_repository(&state, spelling).unwrap();
                assert_eq!(again.outcome, OpenOutcomeDto::AlreadyOpen);
                assert_eq!(again.repository.id, opened.id);
            }
        }
    }

    #[test]
    fn a_location_check_opens_and_closes_with_the_agents_read_methods_only() {
        let temp = TempDir::new();
        let log = temp.0.join("requests.log");
        let result = temp.0.join("result.json");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ipc/repository-wsl.json");
        fs::copy(fixture, &result).unwrap();
        // The agent logs every request after its handshake and answers the two
        // read methods a check may use; anything else is a method it does not serve.
        let body = format!(
            r#"rid() {{ printf '%s' "$1" | sed 's/.*"id":\([0-9][0-9]*\).*/\1/'; }}
reply() {{ printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$1" "$2"; }}
read -r line
reply "$(rid "$line")" '{{"agentVersion":"0.0.0","protocolVersion":5}}'
while read -r line; do
  printf '%s\n' "$line" >> '{log}'
  case "$line" in
    *open_repository*) reply "$(rid "$line")" "$(tr -d '\n' < '{result}')" ;;
    *close_repository*) reply "$(rid "$line")" 'null' ;;
    *) printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32601,"message":"method not found"}}}}\n' "$(rid "$line")" ;;
  esac
done
"#,
            log = log.display(),
            result = result.display(),
        );
        let state = debian(script(&temp, &body));
        let checked = check_location(
            &state,
            unc("wsl.localhost", "Debian", Path::new("/home/u/repo/main")),
            None,
        )
        .unwrap();
        assert_eq!(checked.state, LocationCheckStateDto::Ready);

        let requests = fs::read_to_string(&log).unwrap();
        let methods: Vec<String> = requests
            .lines()
            .map(|line| {
                let request: serde_json::Value = serde_json::from_str(line).unwrap();
                request["method"].as_str().unwrap().into()
            })
            .collect();
        assert_eq!(methods, ["open_repository", "close_repository"]);
        // A check registers nothing in the app either.
        assert_code(list_worktrees(&state, "r1".into()), "unknown_repository");
    }

    #[test]
    fn a_location_check_of_a_distribution_that_is_not_enabled_answers_its_own_state_and_runs_nothing(
    ) {
        let temp = TempDir::new();
        let launched = temp.0.join("launched");
        let state = windows(script(&temp, &format!("touch '{}'\n", launched.display())));
        let checked =
            check_location(&state, r"\\wsl.localhost\Ubuntu\home\u\repo".into(), None).unwrap();
        assert_eq!(checked.state, LocationCheckStateDto::DistributionNotEnabled);
        assert_eq!(
            checked.environment,
            EnvironmentDto::Wsl {
                distro: "Ubuntu".into()
            }
        );
        assert!(checked.root.is_none() && checked.repository_id.is_none());
        assert!(!launched.exists(), "the script was run");
        // A Windows host still refuses a bare Linux path of any distribution.
        for path in ["/home/u/repo", "/mnt/c/Users/user/evolgit"] {
            assert_code(
                check_location(&state, path.into(), None),
                "linux_path_on_windows",
            );
        }
        assert!(!launched.exists(), "the script was run");
    }

    /// Every request the fake agent was sent, with the repository it named.
    fn requests(log: &Path) -> Vec<(String, Option<String>)> {
        fs::read_to_string(log)
            .unwrap()
            .lines()
            .map(|line| {
                let request: serde_json::Value = serde_json::from_str(line).unwrap();
                (
                    request["method"].as_str().unwrap().into(),
                    request["params"]["repositoryId"]
                        .as_str()
                        .map(str::to_owned),
                )
            })
            .collect()
    }

    #[test]
    fn a_duplicate_open_through_the_agent_answers_its_tab_and_closes_the_handle_it_opened() {
        let temp = TempDir::new();
        let log = temp.0.join("requests.log");
        let result = temp.0.join("result.json");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ipc/repository-wsl.json");
        fs::copy(fixture, &result).unwrap();
        // The agent numbers the handles it hands out (r1, r2...), as the real one does.
        let body = format!(
            r#"rid() {{ printf '%s' "$1" | sed 's/.*"id":\([0-9][0-9]*\).*/\1/'; }}
reply() {{ printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$1" "$2"; }}
n=0
read -r line
reply "$(rid "$line")" '{{"agentVersion":"0.0.0","protocolVersion":5}}'
while read -r line; do
  printf '%s\n' "$line" >> '{log}'
  case "$line" in
    *open_repository*)
      n=$((n + 1))
      reply "$(rid "$line")" "$(tr -d '\n' < '{result}' | sed "s/\"id\": \"r3\"/\"id\": \"r$n\"/")" ;;
    *close_repository*) reply "$(rid "$line")" 'null' ;;
    *list_worktrees*) reply "$(rid "$line")" '[]' ;;
    *) printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32601,"message":"method not found"}}}}\n' "$(rid "$line")" ;;
  esac
done
"#,
            log = log.display(),
            result = result.display(),
        );
        let state = debian(script(&temp, &body));
        let path = unc("wsl.localhost", "Debian", Path::new("/home/u/repo/main"));

        let opened = open_repository(&state, path.clone()).unwrap();
        assert_eq!(opened.outcome, OpenOutcomeDto::Opened);
        assert_eq!(&*opened.repository.id, "r1");
        assert!(list_worktrees(&state, opened.repository.id.clone()).is_ok());

        // The second open is the tab, and the handle the agent opened for it is closed
        // again: a duplicate open never leaves an agent handle behind (T4).
        let again = open_repository(&state, path).unwrap();
        assert_eq!(again.outcome, OpenOutcomeDto::AlreadyOpen);
        assert_eq!(again.repository.id, opened.repository.id);
        assert_eq!(
            requests(&log),
            [
                ("open_repository".to_owned(), None),
                ("list_worktrees".to_owned(), Some("r1".to_owned())),
                ("open_repository".to_owned(), None),
                ("close_repository".to_owned(), Some("r2".to_owned())),
            ]
        );
        // The tab is still served by the handle it was opened with.
        assert!(list_worktrees(&state, opened.repository.id.clone()).is_ok());

        // Closing the tab closes that handle, once.
        close_repository(&state, opened.repository.id.clone()).unwrap();
        assert_eq!(
            requests(&log).last(),
            Some(&("close_repository".to_owned(), Some("r1".to_owned())))
        );
    }

    // The slow `/mnt/c` note belongs to the distribution's path, whose filesystem is
    // Linux's: the host OS does not decide it (R3-001).
    #[test]
    fn a_windows_mount_checked_through_the_agent_carries_the_note_in_every_state() {
        let temp = TempDir::new();
        let result = temp.0.join("result.json");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ipc/repository-wsl.json");
        fs::copy(fixture, &result).unwrap();
        // A folder that is not a repository, and one that is not there; nothing else.
        let body = r#"rid() { printf '%s' "$1" | sed 's/.*"id":\([0-9][0-9]*\).*/\1/'; }
error() { printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"refused","data":{"code":%s}}}\n' "$1" "$2"; }
read -r line
printf '{"jsonrpc":"2.0","id":%s,"result":{"agentVersion":"0.0.0","protocolVersion":5}}\n' "$(rid "$line")"
while read -r line; do
  case "$line" in
    *open_repository*gone*) error "$(rid "$line")" '"invalid_path"' ;;
    *open_repository*) error "$(rid "$line")" '"not_a_repository"' ;;
    *path_state*gone*)
        printf '{"jsonrpc":"2.0","id":%s,"result":"missing"}\n' "$(rid "$line")" ;;
    *path_state*) printf '{"jsonrpc":"2.0","id":%s,"result":"file"}\n' "$(rid "$line")" ;;
    *) error "$(rid "$line")" '"internal_error"' ;;
  esac
done
"#;
        let state = windows(script(&temp, body));
        for (path, state_expected) in [
            (
                r"\\wsl.localhost\Debian\mnt\c\Users\user\evolgit",
                LocationCheckStateDto::NotARepository,
            ),
            (
                r"\\wsl.localhost\Debian\mnt\c\Users\user\gone",
                LocationCheckStateDto::MissingFolder,
            ),
            (
                r"\\wsl.localhost\Debian\home\u\repo",
                LocationCheckStateDto::NotARepository,
            ),
        ] {
            let checked = check_location(&state, path.into(), None).unwrap();
            assert_eq!(checked.state, state_expected, "{path}");
            assert_eq!(
                checked.environment,
                EnvironmentDto::Wsl {
                    distro: "Debian".into()
                },
                "{path}"
            );
            let slow = matches!(checked.warnings.as_slice(), [WarningDto::SlowWindowsMount]);
            assert_eq!(slow, path.contains("\\mnt\\c\\"), "{path}: {checked:?}");
        }
    }

    // A check registers nothing, so it must never answer a success that leaves the
    // agent's handle of the repository behind (R4-001).
    #[test]
    fn a_check_that_cannot_release_the_agents_handle_reports_it() {
        let temp = TempDir::new();
        let log = temp.0.join("requests.log");
        let result = temp.0.join("result.json");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ipc/repository-wsl.json");
        fs::copy(fixture, &result).unwrap();
        // The open works and the close is refused: the handle would stay behind.
        let body = format!(
            r#"rid() {{ printf '%s' "$1" | sed 's/.*"id":\([0-9][0-9]*\).*/\1/'; }}
reply() {{ printf '{{"jsonrpc":"2.0","id":%s,"result":%s}}\n' "$1" "$2"; }}
read -r line
reply "$(rid "$line")" '{{"agentVersion":"0.0.0","protocolVersion":5}}'
while read -r line; do
  printf '%s\n' "$line" >> '{log}'
  case "$line" in
    *open_repository*) reply "$(rid "$line")" "$(tr -d '\n' < '{result}')" ;;
    *) printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"The repository could not be closed","data":{{"code":"internal_error"}}}}}}\n' "$(rid "$line")" ;;
  esac
done
"#,
            log = log.display(),
            result = result.display(),
        );
        let state = debian(script(&temp, &body));
        let checked = check_location(
            &state,
            unc("wsl.localhost", "Debian", Path::new("/home/u/repo/main")),
            None,
        );
        let error = checked.unwrap_err();
        assert_eq!(error.code, "agent_failed");
        assert!(error.message.contains("closed"), "{}", error.message);
        // It tried, and it never registered anything in the app either.
        let methods: Vec<String> = requests(&log)
            .into_iter()
            .map(|(method, _)| method)
            .collect();
        assert_eq!(methods, ["open_repository", "close_repository"]);
        assert_code(list_worktrees(&state, "r1".into()), "unknown_repository");
    }
}

/// Stand-in tools for the tests: `/bin/sh` scripts. Unix only, because writing an
/// executable script is.
#[cfg(unix)]
pub(super) mod scripts {
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
        process::Command,
        thread,
        time::Duration,
    };

    /// Writes an executable `/bin/sh` script that is safe to run at once while other
    /// tests fork. A script written in place can be inherited, still open for
    /// writing, by a child another thread forks, and exec then fails with ETXTBSY
    /// until that child execs. So: write `<name>.staging`, chmod, close, rename it
    /// into place, then run it with `EVOLGIT_WARMUP` set (the script exits at once
    /// then) until the exec succeeds, which proves no writer is left. Nothing opens
    /// it for writing afterwards; a rewrite goes through a new staging file.
    pub(crate) fn write_executable(path: &Path, body: &str) {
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
                    thread::sleep(Duration::from_millis(25));
                }
                Ok(_) => return,
                Err(error) => panic!("run {path:?}: {error}"),
            }
        }
        panic!("{path:?} is still busy for writing after 10 s");
    }
}

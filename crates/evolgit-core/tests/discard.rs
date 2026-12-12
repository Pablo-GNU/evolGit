//! Destructive operations are exercised only in system-temp repositories.
#![allow(clippy::unwrap_used)]

use std::{fs, path::Path};

use super::discard_test_support as common;
use crate::{
    CoreError, DiffSide, DiscardAction, DiscardPreview, DiscardRequest, DiscardResult,
    DiscardScope, Repository, RepositoryService,
};
use common::{git, linked, TempDir};
use evolgit_git::path::GitPath;

fn path(name: &str) -> GitPath {
    GitPath::from(name)
}

fn setup(root: &Path) -> (RepositoryService, Repository) {
    let service = RepositoryService::new().with_discard_enabled_for_tests();
    let repo = service.open_repository(root.to_str().unwrap()).unwrap();
    (service, repo)
}

fn request(scope: DiscardScope) -> DiscardRequest {
    DiscardRequest {
        scope,
        delete_new_files: false,
    }
}

fn preview(
    service: &RepositoryService,
    repo: &Repository,
    request: &DiscardRequest,
) -> DiscardPreview {
    service
        .worktree_discard_preview(repo, &repo.root, request)
        .unwrap()
}

fn discard(
    service: &RepositoryService,
    repo: &Repository,
    request: &DiscardRequest,
    preview: &DiscardPreview,
) -> DiscardResult {
    service
        .worktree_discard(repo, &repo.root, request, &preview.review, |_, _| {})
        .unwrap()
}

fn index(dir: &Path) -> Vec<u8> {
    git(dir, &["ls-files", "--stage", "-z"])
}

#[test]
fn file_and_bulk_preview_only_discard_the_reviewed_literal_paths_with_opt_in_for_new_files() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    fs::write(dir.join(".gitignore"), "ignored\n").unwrap();
    fs::write(dir.join("[a]"), "literal base\n").unwrap();
    fs::write(dir.join("a"), "other base\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-m", "literal paths"]);
    let original = index(&dir);
    fs::write(dir.join("tracked.txt"), "staged\n").unwrap();
    git(&dir, &["add", "tracked.txt"]);
    fs::write(dir.join("tracked.txt"), "unstaged as well\n").unwrap();
    fs::write(dir.join("[a]"), "literal edit\n").unwrap();
    fs::write(dir.join("a"), "independent edit\n").unwrap();
    fs::write(dir.join("-staged-new"), b"new staged\n").unwrap();
    git(&dir, &["add", "--", "-staged-new"]);
    fs::write(dir.join("-staged-new"), b"later new bytes\n").unwrap();
    fs::create_dir(dir.join("nested")).unwrap();
    fs::write(dir.join("nested/untracked"), b"\x00new\xff").unwrap();
    fs::write(dir.join("ignored"), "do not touch\n").unwrap();
    let (service, repo) = setup(&dir);

    let file = request(DiscardScope::File(path("[a]")));
    let before = fs::read(dir.join(".git/index")).unwrap();
    let reviewed = preview(&service, &repo, &file);
    assert_eq!(reviewed.steps.len(), 1);
    assert_eq!(reviewed.steps[0].action, DiscardAction::RestoreHead);
    assert_eq!(reviewed.steps[0].paths, [path("[a]")]);
    assert_eq!(
        reviewed.steps[0].action.args(),
        [
            "--literal-pathspecs",
            "restore",
            "--source=HEAD",
            "--staged",
            "--worktree",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
            "--"
        ]
    );
    assert_eq!(fs::read(dir.join("[a]")).unwrap(), b"literal edit\n");
    assert_eq!(fs::read(dir.join(".git/index")).unwrap(), before);
    assert!(reviewed
        .recovery_unavailable_reason
        .contains("Windows and WSL"));
    let result = discard(&service, &repo, &file, &reviewed);
    assert!(result.failure.is_none());
    assert_eq!(result.effects.len(), 1);
    assert_eq!(result.effects[0].path, path("[a]"));
    assert_eq!(result.effects[0].index_changed, Some(false));
    assert_eq!(result.effects[0].worktree_changed, Some(true));
    assert_eq!(fs::read(dir.join("[a]")).unwrap(), b"literal base\n");
    assert_eq!(fs::read(dir.join("a")).unwrap(), b"independent edit\n");

    let bulk = request(DiscardScope::All);
    let reviewed = preview(&service, &repo, &bulk);
    assert_eq!(reviewed.steps[0].paths, [path("a"), path("tracked.txt")]);
    assert_eq!(reviewed.steps.len(), 1);
    assert_eq!(
        reviewed.excluded_new_files,
        [path("-staged-new"), path("nested/untracked")]
    );
    let opt_in = DiscardRequest {
        delete_new_files: true,
        ..bulk.clone()
    };
    assert_eq!(
        service
            .worktree_discard(&repo, &repo.root, &opt_in, &reviewed.review, |_, _| {})
            .unwrap_err(),
        CoreError::StaleDiscardReview
    );
    assert_eq!(
        fs::read(dir.join("tracked.txt")).unwrap(),
        b"unstaged as well\n"
    );
    let result = discard(&service, &repo, &bulk, &reviewed);
    assert!(result.failure.is_none());
    assert_eq!(result.effects[1].path, path("tracked.txt"));
    assert_eq!(result.effects[1].index_changed, Some(true));
    assert_eq!(result.effects[1].worktree_changed, Some(true));
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"base\n");
    assert_eq!(
        fs::read(dir.join("-staged-new")).unwrap(),
        b"later new bytes\n"
    );
    assert_eq!(
        fs::read(dir.join("nested/untracked")).unwrap(),
        b"\x00new\xff"
    );

    for name in ["-staged-new", "nested/untracked"] {
        let file = request(DiscardScope::File(path(name)));
        let reviewed = preview(&service, &repo, &file);
        assert_eq!(reviewed.excluded_new_files, [path(name)]);
        let before = fs::read(dir.join(".git/index")).unwrap();
        assert!(discard(&service, &repo, &file, &reviewed)
            .effects
            .is_empty());
        assert_eq!(fs::read(dir.join(".git/index")).unwrap(), before);
        assert!(dir.join(name).is_file());
    }

    let reviewed = preview(&service, &repo, &opt_in);
    assert_eq!(reviewed.steps[0].action, DiscardAction::DeleteStagedNew);
    assert_eq!(
        reviewed.steps[0].action.args(),
        [
            "--literal-pathspecs",
            "rm",
            "-f",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
            "--"
        ]
    );
    assert_eq!(reviewed.steps[1].action, DiscardAction::DeleteUntracked);
    assert_eq!(
        reviewed.steps[1].action.args(),
        ["--literal-pathspecs", "clean", "-f", "--"]
    );
    let result = discard(&service, &repo, &opt_in, &reviewed);
    assert!(result.failure.is_none());
    assert_eq!(result.effects.len(), 2);
    assert_eq!(result.effects[0].index_changed, Some(true));
    assert_eq!(result.effects[0].worktree_changed, Some(true));
    assert_eq!(result.effects[1].index_changed, Some(false));
    assert_eq!(result.effects[1].worktree_changed, Some(true));
    assert!(!dir.join("-staged-new").exists());
    assert!(!dir.join("nested/untracked").exists());
    assert_eq!(fs::read(dir.join("ignored")).unwrap(), b"do not touch\n");
    assert_eq!(index(&dir), original);
}

#[test]
fn drift_and_a_held_index_lock_leave_bytes_and_raw_index_unchanged_in_the_linked_checkout() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let topic = linked(&dir, "discard-topic");
    fs::write(dir.join("tracked.txt"), b"main untouched\n").unwrap();
    let main_index = fs::read(dir.join(".git/index")).unwrap();
    let (service, repo) = setup(&dir);
    let wt = service
        .open_repository(topic.to_str().unwrap())
        .unwrap()
        .root;
    let filename = "tracked.txt";
    fs::write(topic.join(filename), b"\0first\n").unwrap();
    let git_dir = git(&topic, &["rev-parse", "--absolute-git-dir"]);
    let git_dir = Path::new(std::str::from_utf8(&git_dir).unwrap().trim_end());
    let index_file = git_dir.join("index");
    let lock = git_dir.join("index.lock");
    let before = fs::read(&index_file).unwrap();
    let file = request(DiscardScope::File(path(filename)));
    let review = || {
        service
            .worktree_discard_preview(&repo, &wt, &file)
            .unwrap()
            .review
    };
    let token = review();
    assert_eq!(
        service
            .worktree_discard(&repo, &repo.root, &file, &token, |_, _| {})
            .unwrap_err(),
        CoreError::StaleDiscardReview
    );
    fs::write(topic.join(filename), b"\0other\n").unwrap();
    assert_eq!(
        service
            .worktree_discard(&repo, &wt, &file, &token, |_, _| {})
            .unwrap_err(),
        CoreError::StaleDiscardReview
    );
    assert_eq!(fs::read(&index_file).unwrap(), before);
    assert_eq!(fs::read(topic.join(filename)).unwrap(), b"\0other\n");
    let token = review();
    fs::write(&lock, b"belongs to Git writer").unwrap();
    let mut attempts = Vec::new();
    let error = service
        .worktree_discard(&repo, &wt, &file, &token, |event, path| {
            assert_eq!(path, lock);
            attempts.push((event.attempt, event.max));
        })
        .unwrap_err();
    assert_eq!(
        error,
        CoreError::IndexLocked {
            lock_path: lock.clone()
        }
    );
    assert_eq!(attempts, [(1, 5), (2, 5), (3, 5), (4, 5), (5, 5)]);
    assert_eq!(fs::read(&lock).unwrap(), b"belongs to Git writer");
    assert_eq!(fs::read(&index_file).unwrap(), before);
    assert_eq!(fs::read(topic.join(filename)).unwrap(), b"\0other\n");
    fs::remove_file(lock).unwrap();
    git(&topic, &["add", filename]);
    let staged = fs::read(&index_file).unwrap();
    assert_eq!(
        service
            .worktree_discard(&repo, &wt, &file, &token, |_, _| {})
            .unwrap_err(),
        CoreError::StaleDiscardReview
    );
    assert_eq!(fs::read(&index_file).unwrap(), staged);
    assert_eq!(fs::read(topic.join(filename)).unwrap(), b"\0other\n");
    let result = service
        .worktree_discard(&repo, &wt, &file, &review(), |_, _| {})
        .unwrap();
    assert!(result.failure.is_none());
    assert_eq!(fs::read(topic.join(filename)).unwrap(), b"base\n");
    assert_eq!(fs::read(dir.join(filename)).unwrap(), b"main untouched\n");
    assert_eq!(fs::read(dir.join(".git/index")).unwrap(), main_index);
}

#[test]
fn discard_only_the_reviewed_hunk_and_never_treat_a_new_file_hunk_as_deletion() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let file = "tracked.txt";
    let base: String = (1..=24).map(|n| format!("[{n:02}]\n")).collect();
    let second = base.replace("[18]", "second");
    let both = second.replace("[02]", "first");
    let untouched = "untouched.txt";
    fs::write(dir.join(file), &base).unwrap();
    fs::write(dir.join(untouched), "independent file\n").unwrap();
    let set_mtime = |name, days: u64| {
        use std::time::{Duration, UNIX_EPOCH};
        fs::OpenOptions::new()
            .write(true)
            .open(dir.join(name))
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(days * 86_400))
            .unwrap();
    };
    set_mtime(untouched, 1);
    git(&dir, &["add", "--", file, untouched]);
    git(&dir, &["commit", "-m", "two-hunk base"]);
    let (service, repo) = setup(&dir);
    let hunk = |side, file| {
        let path = path(file);
        let diff = service
            .worktree_diff(&repo, &repo.root, side, &path)
            .unwrap();
        request(DiscardScope::Hunk {
            path,
            side,
            index: 0,
            review: diff.hunk_review.unwrap(),
        })
    };
    for (side, action) in [
        (DiffSide::Unstaged, DiscardAction::ReverseUnstagedHunk),
        (DiffSide::Staged, DiscardAction::ReverseStagedHunk),
    ] {
        fs::write(dir.join(file), &both).unwrap();
        if side == DiffSide::Staged {
            set_mtime(file, 1);
            git(&dir, &["add", file]);
            set_mtime(untouched, 2);
        }
        let untouched_stat = git(&dir, &["ls-files", "--debug", "--", untouched]);
        let before = fs::read(dir.join(".git/index")).unwrap();
        let req = hunk(side, file);
        let reviewed = preview(&service, &repo, &req);
        let patch = reviewed.steps[0].patch.as_deref().unwrap();
        assert!(patch.contains("+first\n"));
        assert!(!patch.contains("second"));
        assert_eq!(reviewed.steps[0].action, action);
        let changed = both.replace("second", "drift outside the selected hunk");
        fs::write(dir.join(file), &changed).unwrap();
        let error = service
            .worktree_discard(&repo, &repo.root, &req, &reviewed.review, |_, _| {})
            .unwrap_err();
        assert_eq!(error, CoreError::StaleDiscardReview);
        assert_eq!(fs::read(dir.join(".git/index")).unwrap(), before);
        assert_eq!(fs::read(dir.join(file)).unwrap(), changed.as_bytes());
        fs::write(dir.join(file), &both).unwrap();
        if side == DiffSide::Staged {
            // Make the restored bytes match the index while the cached stat
            // data differs, independent of the filesystem's clock granularity.
            set_mtime(file, 2);
        }
        let result = discard(&service, &repo, &req, &reviewed);
        assert_eq!(result.failure, None, "{side:?}");
        assert!(result.unattempted_paths.is_empty());
        assert_eq!(result.effects.len(), 1);
        assert_eq!(result.effects[0].path, path(file));
        assert_eq!(
            git(&dir, &["ls-files", "--debug", "--", untouched]),
            untouched_stat
        );
        assert_eq!(
            fs::read(dir.join(untouched)).unwrap(),
            b"independent file\n"
        );
        assert_eq!(
            result.effects[0].index_changed,
            Some(side == DiffSide::Staged)
        );
        assert_eq!(result.effects[0].worktree_changed, Some(true));
        assert_eq!(fs::read(dir.join(file)).unwrap(), second.as_bytes());
        if side == DiffSide::Unstaged {
            assert_eq!(fs::read(dir.join(".git/index")).unwrap(), before);
        } else {
            assert_eq!(git(&dir, &["show", ":tracked.txt"]), second.as_bytes());
        }
    }
    fs::write(dir.join("new"), "staged new\n").unwrap();
    git(&dir, &["add", "new"]);
    fs::write(dir.join("new"), "edited new\n").unwrap();
    let before = fs::read(dir.join(".git/index")).unwrap();
    for side in [DiffSide::Staged, DiffSide::Unstaged] {
        let req = DiscardRequest {
            delete_new_files: true,
            ..hunk(side, "new")
        };
        let err = service
            .worktree_discard_preview(&repo, &repo.root, &req)
            .unwrap_err();
        assert_eq!(err.code(), "invalid_path");
        assert_eq!(fs::read(dir.join(".git/index")).unwrap(), before);
        assert_eq!(fs::read(dir.join("new")).unwrap(), b"edited new\n");
    }
}

#[cfg(unix)]
#[test]
fn a_lock_held_between_bulk_steps_refuses_the_pending_delete_and_reports_the_completed_restore() {
    use common::write_executable;
    use evolgit_git::GitRunner;

    let temp = TempDir::new();
    let dir = temp.committed_repo();
    fs::write(dir.join("tracked.txt"), b"edit\n").unwrap();
    fs::write(dir.join("untracked"), b"keep\n").unwrap();
    let wrapper = temp.path().join("git-wrapper");
    write_executable(
        &wrapper,
        r#"
for arg in "$@"; do
    if [ "$arg" = restore ]; then
        git "$@" || exit $?
        printf 'external writer' > "$9/.git/index.lock"
        exit $?
    fi
done
exec git "$@"
"#,
    );
    let service = RepositoryService::with_runner(GitRunner::new().with_program(wrapper))
        .with_discard_enabled_for_tests();
    let repo = service.open_repository(dir.to_str().unwrap()).unwrap();
    let req = DiscardRequest {
        scope: DiscardScope::All,
        delete_new_files: true,
    };
    let reviewed = preview(&service, &repo, &req);
    let mut attempts = Vec::new();
    let lock = dir.join(".git/index.lock");
    let result = service
        .worktree_discard(&repo, &repo.root, &req, &reviewed.review, |event, path| {
            assert_eq!(path, lock);
            attempts.push((event.attempt, event.max));
        })
        .unwrap();
    assert_eq!(result.effects.len(), 1);
    assert_eq!(result.effects[0].path, path("tracked.txt"));
    assert_eq!(result.effects[0].index_changed, Some(false));
    assert_eq!(result.effects[0].worktree_changed, Some(true));
    let failure = result.failure.unwrap();
    assert_eq!(failure.action, DiscardAction::DeleteUntracked);
    assert_eq!(
        failure.error,
        CoreError::IndexLocked {
            lock_path: lock.clone()
        }
    );
    assert_eq!(attempts, [(1, 5), (2, 5), (3, 5), (4, 5), (5, 5)]);
    assert_eq!(fs::read(&lock).unwrap(), b"external writer");
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"base\n");
    assert_eq!(fs::read(dir.join("untracked")).unwrap(), b"keep\n");
}

#[cfg(unix)]
#[test]
fn partial_failure_observes_changes_even_within_the_failed_git_call() {
    use common::write_executable;
    use evolgit_git::GitRunner;

    let temp = TempDir::new();
    let dir = temp.committed_repo();
    fs::write(dir.join("tracked.txt"), b"staged change\n").unwrap();
    git(&dir, &["add", "tracked.txt"]);
    fs::write(dir.join("a"), b"new a\n").unwrap();
    fs::write(dir.join("b"), b"new b\n").unwrap();
    let wrapper = temp.path().join("git-wrapper");
    write_executable(
        &wrapper,
        r#"
for arg in "$@"; do
    if [ "$arg" = clean ]; then
        git -C "$9" --literal-pathspecs clean -f -- a || exit $?
        printf 'forced partial clean failure\n' >&2
        exit 23
    fi
done
exec git "$@"
"#,
    );
    let service = RepositoryService::with_runner(GitRunner::new().with_program(wrapper))
        .with_discard_enabled_for_tests();
    let repo = service.open_repository(dir.to_str().unwrap()).unwrap();
    let req = DiscardRequest {
        scope: DiscardScope::All,
        delete_new_files: true,
    };
    let reviewed = preview(&service, &repo, &req);
    let result = discard(&service, &repo, &req, &reviewed);
    let failure = result.failure.unwrap();
    assert_eq!(failure.action, DiscardAction::DeleteUntracked);
    assert_eq!(
        failure.error,
        CoreError::GitFailed {
            code: Some(23),
            stderr: "forced partial clean failure\n".into()
        }
    );
    let effects = result
        .effects
        .into_iter()
        .map(|effect| (effect.path, effect.index_changed, effect.worktree_changed))
        .collect::<Vec<_>>();
    assert_eq!(
        effects,
        [
            (path("tracked.txt"), Some(true), Some(true)),
            (path("a"), Some(false), Some(true)),
            (path("b"), Some(false), Some(false)),
        ]
    );
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"base\n");
    assert_eq!(git(&dir, &["show", ":tracked.txt"]), b"base\n");
    assert!(!dir.join("a").exists());
    assert_eq!(fs::read(dir.join("b")).unwrap(), b"new b\n");
}

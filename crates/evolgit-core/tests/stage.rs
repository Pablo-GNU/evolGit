#![allow(clippy::unwrap_used)]

mod common;

use std::{fs, path::Path};

use common::{git, linked, TempDir};
use evolgit_core::{
    CoreError, DiffContent, DiffSide, Repository, RepositoryService, StageDirection, StageScope,
};
use evolgit_git::{path::GitPath, CancelToken, CommitPlan};

fn index(dir: &Path) -> Vec<u8> {
    git(dir, &["ls-files", "--stage", "-z"])
}

fn indexed_file(dir: &Path) -> Vec<u8> {
    git(dir, &["show", ":tracked.txt"])
}

fn open(service: &RepositoryService, path: &Path) -> Repository {
    service.open_repository(path.to_str().unwrap()).unwrap()
}

#[test]
fn all_and_literal_file_actions_refresh_only_the_selected_index() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let topic = linked(&main, "topic");
    let other_temp = TempDir::new();
    let other = other_temp.committed_repo();
    for dir in [&main, &topic, &other] {
        fs::write(dir.join("tracked.txt"), b"dirty\n").unwrap();
        fs::write(dir.join("new[1].txt"), b"new\n").unwrap();
        fs::write(dir.join("new1.txt"), b"not selected\n").unwrap();
    }
    let service = RepositoryService::new();
    let repo = open(&service, &main);
    let worktree = open(&service, &topic).root;
    let foreign = open(&service, &other).root;
    let before_main = index(&main);
    let before_other = index(&other);
    let before_topic = index(&topic);
    let snapshot = || service.commit_context(&repo, &worktree).unwrap().snapshot;
    let action = |direction, scope| {
        let result = service
            .worktree_stage(&repo, &worktree, direction, &scope, &snapshot(), |_, _| {})
            .unwrap();
        assert_eq!(result, service.worktree_status(&repo, &worktree).unwrap());
        assert_eq!(index(&main), before_main);
        assert_eq!(index(&other), before_other);
        assert_eq!(fs::read(topic.join("tracked.txt")).unwrap(), b"dirty\n");
        assert_eq!(fs::read(topic.join("new[1].txt")).unwrap(), b"new\n");
        result.groups
    };
    let name = GitPath::from("new[1].txt");
    let file = StageScope::File(name.clone());
    let error = service
        .worktree_stage(
            &repo,
            &foreign,
            StageDirection::Stage,
            &file,
            &snapshot(),
            |_, _| {},
        )
        .unwrap_err();
    assert_eq!(error.code(), "path_outside_repository");
    assert_eq!(
        error.to_string(),
        "Path is not a worktree of this repository"
    );
    let error = service
        .worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            &file,
            &snapshot(),
            |_, _| {},
        )
        .unwrap_err();
    assert_eq!(error.code(), "stale_snapshot");
    assert_eq!(index(&main), before_main);
    assert_eq!(index(&other), before_other);
    assert_eq!(index(&topic), before_topic);

    let status = action(StageDirection::Stage, file.clone());
    assert_eq!(status.staged.len(), 1);
    assert_eq!(status.staged[0].path, name);
    assert_eq!(status.untracked, vec![GitPath::from("new1.txt")]);
    assert_eq!(indexed_file(&topic), b"base\n");
    let status = action(StageDirection::Unstage, file);
    assert!(status.staged.is_empty());
    assert_eq!(status.untracked.len(), 2);
    assert_eq!(index(&topic), before_topic);

    let status = action(StageDirection::Stage, StageScope::All);
    assert_eq!(status.staged.len(), 3);
    assert!(status.unstaged.is_empty() && status.untracked.is_empty());
    assert_eq!(indexed_file(&topic), b"dirty\n");
    let status = action(StageDirection::Unstage, StageScope::All);
    assert!(status.staged.is_empty());
    assert_eq!(status.unstaged.len(), 1);
    assert_eq!(status.untracked.len(), 2);
    assert_eq!(index(&topic), before_topic);
}

#[test]
fn only_the_reviewed_hunk_moves_and_stale_review_refuses_without_writing() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let base: String = (1..=24).map(|n| format!("line {n:02}\n")).collect();
    let first = base.replace("line 02\n", "line 02\ninserted\n");
    let second = base.replace("line 18\n", "changed\n");
    let both = first.replace("line 18\n", "changed\n");
    fs::write(dir.join("tracked.txt"), &base).unwrap();
    git(&dir, &["commit", "-am", "multi-hunk base"]);
    fs::write(dir.join("tracked.txt"), &both).unwrap();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let path = GitPath::from("tracked.txt");
    let review = |side, index| {
        let diff = service
            .worktree_diff(&repo, &repo.root, side, &path)
            .unwrap();
        let DiffContent::Patch { header, hunks } = &diff.content else {
            panic!("expected a patch, got {:?}", diff.content);
        };
        assert!(header.ends_with("--- a/tracked.txt\n+++ b/tracked.txt\n"));
        assert_eq!(hunks.len(), 2);
        StageScope::Hunk {
            path: path.clone(),
            index,
            review: diff.hunk_review.unwrap(),
        }
    };
    let snapshot = || service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let index_path = dir.join(".git/index");
    let before = fs::read(&index_path).unwrap();
    let stale = review(DiffSide::Unstaged, 1);
    let changed = both.replace("changed\n", "changed again\n");
    fs::write(dir.join("tracked.txt"), &changed).unwrap();
    let error = service
        .worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            &stale,
            &snapshot(),
            |_, _| {},
        )
        .unwrap_err();
    assert_eq!(error.code(), "stale_snapshot");
    assert_eq!(error.to_string(), "The selected changes no longer match; refresh and review them again before staging or unstaging");
    assert_eq!(fs::read(&index_path).unwrap(), before);
    assert_eq!(
        fs::read(dir.join("tracked.txt")).unwrap(),
        changed.as_bytes()
    );
    fs::write(dir.join("tracked.txt"), &both).unwrap();

    let stage = service
        .worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            &review(DiffSide::Unstaged, 1),
            &snapshot(),
            |_, _| {},
        )
        .unwrap();
    assert_eq!(indexed_file(&dir), second.as_bytes());
    assert_eq!(stage.groups.staged[0].path, path);
    assert_eq!(stage.groups.unstaged[0].path, path);

    git(&dir, &["add", "-A"]);
    let unstage = service
        .worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Unstage,
            &review(DiffSide::Staged, 0),
            &snapshot(),
            |_, _| {},
        )
        .unwrap();
    assert_eq!(indexed_file(&dir), second.as_bytes());
    assert_eq!(unstage, stage);
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), both.as_bytes());
}

#[test]
fn checkout_replaced_during_lock_wait_cannot_redirect_the_write() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let topic = linked(&main, "topic");
    let foreign = temp.path().join("foreign");
    git(
        temp.path(),
        &[
            "clone",
            "--local",
            "--template=",
            "--branch",
            "topic",
            main.to_str().unwrap(),
            "foreign",
        ],
    );
    for dir in [&topic, &foreign] {
        fs::write(dir.join("tracked.txt"), b"same dirty status\n").unwrap();
    }
    let service = RepositoryService::new();
    let repo = open(&service, &main);
    let worktree = open(&service, &topic).root;
    let snapshot = service.commit_context(&repo, &worktree).unwrap().snapshot;
    let git_dir = git(&topic, &["rev-parse", "--absolute-git-dir"]);
    let original_index = Path::new(std::str::from_utf8(&git_dir).unwrap().trim_end()).join("index");
    let original = fs::read(&original_index).unwrap();
    let substitute = fs::read(foreign.join(".git/index")).unwrap();
    let lock = original_index.with_file_name("index.lock");
    fs::write(&lock, b"external writer").unwrap();

    let error = service
        .worktree_stage(
            &repo,
            &worktree,
            StageDirection::Stage,
            &StageScope::All,
            &snapshot,
            |attempt, path| {
                assert_eq!((attempt.attempt, attempt.max), (1, 5));
                fs::rename(&topic, temp.path().join("former topic")).unwrap();
                fs::rename(&foreign, &topic).unwrap();
                fs::remove_file(path).unwrap();
            },
        )
        .unwrap_err();
    assert_eq!(error.code(), "worktree_missing");
    assert_eq!(
        error.to_string(),
        format!("Worktree directory is unavailable: {worktree}")
    );
    assert_eq!(fs::read(original_index).unwrap(), original);
    assert_eq!(fs::read(topic.join(".git/index")).unwrap(), substitute);
    assert_eq!(
        fs::read(topic.join("tracked.txt")).unwrap(),
        b"same dirty status\n"
    );
    assert!(!lock.exists());
}

#[test]
fn held_index_lock_retries_and_commit_shares_write_exclusion_across_linked_worktrees() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let topic = linked(&main, "topic");
    let service = RepositoryService::new();
    let repo = open(&service, &main);
    let linked_repo = open(&service, &topic);
    let mut attempts = Vec::new();
    fs::write(main.join("tracked.txt"), b"dirty\n").unwrap();
    let lock = main.join(".git/index.lock");
    fs::write(&lock, b"external writer").unwrap();
    let before = fs::read(main.join(".git/index")).unwrap();
    let snapshot = service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let commit_snapshot = service
        .commit_context(&linked_repo, &linked_repo.root)
        .unwrap()
        .snapshot;
    let plan = CommitPlan {
        message: "must not commit".into(),
        ..CommitPlan::default()
    };
    let error = service
        .worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            &StageScope::All,
            &snapshot,
            |attempt, path| {
                assert_eq!(path.canonicalize().unwrap(), lock.canonicalize().unwrap());
                if attempts.is_empty() {
                    let error = service
                        .commit(
                            &linked_repo,
                            &linked_repo.root,
                            &plan,
                            &commit_snapshot,
                            &CancelToken::new(),
                            |_| {},
                        )
                        .unwrap_err();
                    assert_eq!(error.code(), "write_busy");
                    assert_eq!(
                        error.to_string(),
                        "Another write of this repository is still running"
                    );
                }
                attempts.push((attempt.attempt, attempt.max));
            },
        )
        .unwrap_err();
    assert_eq!(error.code(), "index_locked");
    let CoreError::IndexLocked { lock_path } = &error else {
        panic!("expected index lock path: {error}");
    };
    assert_eq!(
        lock_path.canonicalize().unwrap(),
        lock.canonicalize().unwrap()
    );
    assert_eq!(error.to_string(), format!("Another Git process holds the index lock {}. EvolGit does not remove it; wait for that process to finish, then retry", lock_path.display()));
    assert_eq!(attempts, vec![(1, 5), (2, 5), (3, 5), (4, 5), (5, 5)]);
    assert_eq!(fs::read(&lock).unwrap(), b"external writer");
    assert_eq!(fs::read(main.join(".git/index")).unwrap(), before);
    assert_eq!(fs::read(main.join("tracked.txt")).unwrap(), b"dirty\n");
    assert_eq!(indexed_file(&topic), b"base\n");

    // Simulate the external owner releasing its lock after creating a path.
    // The reviewed bulk staging set must be checked after the wait, not before.
    let late = main.join("new-during-wait");
    let error = service
        .worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            &StageScope::All,
            &snapshot,
            |attempt, path| {
                assert_eq!((attempt.attempt, attempt.max), (1, 5));
                fs::write(&late, b"not reviewed\n").unwrap();
                fs::remove_file(path).unwrap();
            },
        )
        .unwrap_err();
    assert_eq!(error.code(), "stale_snapshot");
    assert_eq!(error.to_string(), "The selected changes no longer match; refresh and review them again before staging or unstaging");
    assert_eq!(fs::read(main.join(".git/index")).unwrap(), before);
    assert_eq!(fs::read(main.join("tracked.txt")).unwrap(), b"dirty\n");
    assert_eq!(fs::read(late).unwrap(), b"not reviewed\n");
    assert!(!lock.exists());
}

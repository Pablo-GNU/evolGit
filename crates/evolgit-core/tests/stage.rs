#![allow(clippy::unwrap_used)]

mod common;

use std::{fs, path::Path};

use common::{git, git_output, linked, TempDir};
use evolgit_core::repository::StageEvent;
use evolgit_core::{
    CoreError, DiffContent, DiffSide, Repository, RepositoryService, StageDirection, StageScope,
};
use evolgit_git::{path::GitPath, status::ChangeKind, CancelToken, CommitPlan};

fn index(dir: &Path) -> Vec<u8> {
    git(dir, &["ls-files", "--stage", "-z"])
}

fn indexed_file(dir: &Path) -> Vec<u8> {
    git(dir, &["show", ":tracked.txt"])
}

fn open(service: &RepositoryService, path: &Path) -> Repository {
    service.open_repository(path.to_str().unwrap()).unwrap()
}

fn stale_bytes(name: &str, scope: StageScope, wait: bool) {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let dir = linked(&main, "topic");
    let service = RepositoryService::new();
    let repo = open(&service, &main);
    let tree = open(&service, &dir).root;
    for file in ["tracked.txt", "new.txt"] {
        fs::write(dir.join(file), b"reviewed\n").unwrap();
    }
    let before = index(&dir);
    let snapshot = service.commit_context(&repo, &tree).unwrap().snapshot;
    let side = if name == "tracked.txt" {
        DiffSide::Unstaged
    } else {
        DiffSide::Untracked
    };
    service
        .reviewed_worktree_diff(&repo, &tree, side, &GitPath::from(name), Some(&snapshot))
        .unwrap();
    let edit = || fs::write(dir.join(name), b"external\n").unwrap();
    if wait {
        let git_dir = String::from_utf8(git(&dir, &["rev-parse", "--absolute-git-dir"])).unwrap();
        fs::write(Path::new(git_dir.trim()).join("index.lock"), b"held").unwrap();
    } else {
        edit();
    }
    let result = service.worktree_stage(
        &repo,
        &tree,
        StageDirection::Stage,
        &scope,
        &snapshot,
        |event| {
            if let StageEvent::WaitingForLock { path, .. } = event {
                assert!(wait);
                edit();
                fs::remove_file(path).unwrap();
            }
        },
    );
    assert_eq!(result.unwrap_err().code(), "stale_snapshot");
    assert_eq!(index(&dir), before);
    assert_eq!(fs::read(dir.join(name)).unwrap(), b"external\n");
    assert_eq!(indexed_file(&main), b"base\n");
}

#[test]
fn same_size_and_restored_mtime_are_not_proof_of_reviewed_content() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let path = dir.join("artifact");
    fs::write(&path, b"reviewed").unwrap();
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    let set_time = || {
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(stamp)
            .unwrap()
    };
    set_time();
    let before = index(&dir);
    // Age ctime out of the racy window. Reading a cold artifact would update
    // this old atime on both strictatime and relatime filesystems.
    #[cfg(target_os = "linux")]
    {
        let times = fs::FileTimes::new().set_accessed(stamp);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(times)
            .unwrap();
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
    let snapshot = service.commit_context(&repo, &repo.root).unwrap().snapshot;
    #[cfg(target_os = "linux")]
    assert_eq!(fs::metadata(&path).unwrap().accessed().unwrap(), stamp);
    fs::write(&path, b"external").unwrap();
    set_time();
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), stamp);
    for scope in [StageScope::File(GitPath::from("artifact")), StageScope::All] {
        let error = service
            .worktree_stage(
                &repo,
                &repo.root,
                StageDirection::Stage,
                &scope,
                &snapshot,
                |_| {},
            )
            .unwrap_err();
        assert_eq!(error.code(), "stale_snapshot");
        assert_eq!(index(&dir), before);
        assert_eq!(fs::read(&path).unwrap(), b"external");
    }
}

#[cfg(unix)]
#[test]
fn dangling_link_reviews_its_target_without_following_it() {
    use std::os::unix::fs::symlink;
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let path = dir.join("link");
    let name = GitPath::from("link");
    symlink("missing", &path).unwrap();
    let context = || service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let stage = |snapshot| {
        service.worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            &StageScope::All,
            snapshot,
            |_| {},
        )
    };
    let before = index(&dir);
    let snapshot = context();
    service
        .reviewed_worktree_diff(
            &repo,
            &repo.root,
            DiffSide::Untracked,
            &name,
            Some(&snapshot),
        )
        .unwrap();
    fs::remove_file(&path).unwrap();
    symlink("another", &path).unwrap();
    assert_eq!(stage(&snapshot).unwrap_err().code(), "stale_snapshot");
    assert_eq!(index(&dir), before);
    stage(&context()).unwrap();
    assert_eq!(git(&dir, &["show", ":link"]), b"another");
    assert_eq!(fs::read_link(path).unwrap(), Path::new("another"));
}

#[test]
fn unborn_nested_repository_does_not_ask_the_user_to_check_access() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    git(&dir, &["init", "--template=", "-b", "main", "unborn"]);
    fs::write(dir.join("tracked.txt"), "also dirty\n").unwrap();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let snapshot = service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let before = index(&dir);
    let error = service
        .worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            &StageScope::All,
            &snapshot,
            |_| panic!("not drift"),
        )
        .unwrap_err();
    assert_ne!(error.code(), "stage_unreadable");
    assert_eq!(error.code(), "git_failed");
    assert!(
        error
            .to_string()
            .contains("'unborn/' does not have a commit checked out"),
        "{error}"
    );
    assert_eq!(index(&dir), before);
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"also dirty\n");
}

#[test]
fn only_a_bound_review_authorizes_each_staging_scope() {
    use evolgit_git::{status::parse_status, GitRunner};
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    fs::write(dir.join("tracked.txt"), "dirty\n").unwrap();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let report = parse_status(&GitRunner::new().status(&dir).unwrap().stdout).unwrap();
    let unbound = evolgit_core::WriteSnapshot::from_status(&report);
    let path = GitPath::from("tracked.txt");
    let bound = service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let review = service
        .reviewed_worktree_diff(&repo, &repo.root, DiffSide::Unstaged, &path, Some(&bound))
        .unwrap()
        .hunk_review
        .unwrap();
    let before = index(&dir);
    for scope in [
        StageScope::All,
        StageScope::File(path.clone()),
        StageScope::Hunk {
            path,
            index: 0,
            review,
        },
    ] {
        let run = |snapshot: &evolgit_core::WriteSnapshot| {
            service.worktree_stage(
                &repo,
                &repo.root,
                StageDirection::Stage,
                &scope,
                snapshot,
                |_| {},
            )
        };
        assert_eq!(run(&unbound).unwrap_err().code(), "stale_snapshot");
        assert_eq!(index(&dir), before);
        run(&bound).unwrap();
        assert_eq!(indexed_file(&dir), b"dirty\n");
        git(&dir, &["restore", "--staged", "--", "tracked.txt"]);
    }
}

#[cfg(unix)]
#[test]
fn only_byte_reviews_accept_identical_content_after_a_stamp_change() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let context = || service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let stage = |snapshot: &evolgit_core::WriteSnapshot| {
        service.worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            &StageScope::All,
            snapshot,
            |_| {},
        )
    };
    let before = index(&dir);
    let file = dir.join("tracked.txt");
    fs::write(&file, b"reviewed\n").unwrap();
    let recent = context();
    let path = GitPath::from("tracked.txt");
    std::thread::sleep(std::time::Duration::from_secs(3));
    let diff = || {
        service.reviewed_worktree_diff(&repo, &repo.root, DiffSide::Unstaged, &path, Some(&recent))
    };
    diff().unwrap();
    stage(&recent).unwrap();
    assert_eq!(indexed_file(&dir), b"reviewed\n");
    git(&dir, &["restore", "--staged", "--", "tracked.txt"]);

    let collapsed = context();
    let aged = context();
    service
        .reviewed_worktree_diff(&repo, &repo.root, DiffSide::Unstaged, &path, Some(&aged))
        .unwrap();
    stage(&aged).unwrap();
    assert_eq!(indexed_file(&dir), b"reviewed\n");
    git(&dir, &["restore", "--staged", "--", "tracked.txt"]);

    // Even a diff must not upgrade a stat-only review into a byte review.
    fs::File::open(&file)
        .unwrap()
        .set_modified(std::time::SystemTime::now())
        .unwrap();
    for snapshot in [&collapsed, &aged] {
        assert_eq!(stage(snapshot).unwrap_err().code(), "stale_snapshot");
        assert_eq!(index(&dir), before);
        assert_eq!(fs::read(&file).unwrap(), b"reviewed\n");
    }
    fs::write(&file, b"external\n").unwrap();
    assert_eq!(stage(&aged).unwrap_err().code(), "stale_snapshot");
    assert_eq!(index(&dir), before);
    assert_eq!(fs::read(&file).unwrap(), b"external\n");
    assert_eq!(diff().unwrap_err().code(), "stale_snapshot");
    assert_eq!(stage(&recent).unwrap_err().code(), "stale_snapshot");
    assert_eq!(index(&dir), before);
    fs::write(&file, b"reviewed\n").unwrap();
    stage(&recent).unwrap();
    assert_eq!(indexed_file(&dir), b"reviewed\n");
}

#[test]
fn nested_repository_and_tracked_gitlink_review_the_checked_out_commit() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let nested = dir.join("nested");
    git(&dir, &["init", "--template=", "-b", "main", "nested"]);
    let advance = || {
        git(&nested, &["commit", "--allow-empty", "-m", "advance"]);
    };
    advance();
    let context = || service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let stage = |snapshot: &evolgit_core::WriteSnapshot| {
        service.worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            &StageScope::All,
            snapshot,
            |_| {},
        )
    };
    for side in [DiffSide::Untracked, DiffSide::Unstaged] {
        if side == DiffSide::Unstaged {
            git(&dir, &["commit", "-m", "track gitlink"]);
            advance();
        }
        let status = service.worktree_status(&repo, &repo.root).unwrap();
        let name = if side == DiffSide::Untracked {
            &status.groups.untracked[0]
        } else {
            &status.groups.unstaged[0].path
        };
        let before = index(&dir);
        let snapshot = context();
        service
            .reviewed_worktree_diff(&repo, &repo.root, side, name, Some(&snapshot))
            .unwrap();
        advance();
        assert_eq!(stage(&snapshot).unwrap_err().code(), "stale_snapshot");
        assert_eq!(index(&dir), before);
        let fresh = context();
        fs::write(nested.join("local"), b"not part of gitlink").unwrap();
        stage(&fresh).unwrap();
        assert_eq!(
            git(&dir, &["rev-parse", ":nested"]),
            git(&nested, &["rev-parse", "HEAD"])
        );
        assert_eq!(
            fs::read(nested.join("local")).unwrap(),
            b"not part of gitlink"
        );
    }
}

#[cfg(unix)]
#[test]
fn unreadable_input_blocks_bulk_but_not_other_files_or_a_fresh_read() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let path = dir.join("locked.txt");
    fs::write(&path, b"locked").unwrap();
    fs::write(dir.join("tracked.txt"), b"unrelated").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    let before = index(&dir);
    let context = || service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let snapshot = context();
    let stage = |scope: &StageScope, snapshot: &evolgit_core::WriteSnapshot| {
        service.worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            scope,
            snapshot,
            |_| panic!("not drift"),
        )
    };
    let name = GitPath::from("locked.txt");
    let error = service
        .reviewed_worktree_diff(
            &repo,
            &repo.root,
            DiffSide::Untracked,
            &name,
            Some(&snapshot),
        )
        .unwrap_err();
    assert_eq!(error.code(), "stage_unreadable");
    assert_eq!(error.to_string(), "Cannot read locked.txt for staging. Nothing was staged. Check access, then refresh and review again.");
    assert_eq!(stage(&StageScope::All, &snapshot).unwrap_err(), error);
    assert_eq!(index(&dir), before);
    stage(&StageScope::File(GitPath::from("tracked.txt")), &snapshot).unwrap();
    assert_eq!(indexed_file(&dir), b"unrelated");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    stage(&StageScope::All, &context()).unwrap();
    assert_eq!(git(&dir, &["show", ":locked.txt"]), b"locked");
}

#[test]
fn stale_file_bytes() {
    stale_bytes(
        "tracked.txt",
        StageScope::File(GitPath::from("tracked.txt")),
        false,
    );
}

#[test]
fn stale_all_bytes() {
    stale_bytes("tracked.txt", StageScope::All, false);
}

#[test]
fn stale_untracked_bytes_after_wait() {
    stale_bytes("new.txt", StageScope::All, true);
}

#[test]
fn a_reviewed_deletion_cannot_stage_a_replacement_or_pick_up_an_unrelated_edit() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let path = dir.join("tracked.txt");
    fs::remove_file(&path).unwrap();
    fs::write(dir.join("new.txt"), b"new\n").unwrap();
    let snapshot = service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let before = index(&dir);
    let scope = StageScope::File(GitPath::from("tracked.txt"));
    let stage = |scope| {
        service.worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            scope,
            &snapshot,
            |_| {},
        )
    };
    fs::write(&path, b"external\n").unwrap();
    for target in [&scope, &StageScope::All] {
        assert_eq!(stage(target).unwrap_err().code(), "stale_snapshot");
        assert_eq!(index(&dir), before);
        assert_eq!(fs::read(&path).unwrap(), b"external\n");
    }
    fs::remove_file(&path).unwrap();
    fs::write(dir.join("new.txt"), b"changed\n").unwrap();
    let status = stage(&scope).unwrap();
    assert_eq!(status.groups.staged[0].kind, ChangeKind::Deleted);
    assert_eq!(status.groups.untracked, [GitPath::from("new.txt")]);
    assert!(index(&dir).is_empty());
}

#[test]
fn stale_file_retry_after_lock() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let name = "tracked.txt";
    fs::write(dir.join(name), b"reviewed\n").unwrap();
    let snapshot = service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let scope = StageScope::File(GitPath::from(name));
    let before = index(&dir);
    let stage = || {
        service.worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Stage,
            &scope,
            &snapshot,
            |_| {},
        )
    };
    let lock = dir.join(".git/index.lock");
    fs::write(&lock, b"held").unwrap();
    assert_eq!(stage().unwrap_err().code(), "index_locked");
    fs::remove_file(lock).unwrap();
    fs::write(dir.join(name), b"external\n").unwrap();
    assert_eq!(stage().unwrap_err().code(), "stale_snapshot");
    assert_eq!(index(&dir), before);
    assert_eq!(fs::read(dir.join(name)).unwrap(), b"external\n");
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
            .worktree_stage(&repo, &worktree, direction, &scope, &snapshot(), |_| {})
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
            |_| {},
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
            |_| {},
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
fn unstaging_one_file_on_an_unborn_branch_preserves_the_other_staged_file() {
    unstage_on_an_unborn_branch(StageScope::File(GitPath::from("new[1].txt")));
}

#[test]
fn unstaging_all_on_an_unborn_branch_clears_the_index() {
    unstage_on_an_unborn_branch(StageScope::All);
}

fn unstage_on_an_unborn_branch(scope: StageScope) {
    let temp = TempDir::new();
    let dir = temp.path();
    git(dir, &["init", "--template=", "-b", "main"]);
    git(dir, &["config", "core.autocrlf", "false"]);
    let file = GitPath::from("new[1].txt");
    let other = GitPath::from("new1.txt");
    fs::write(dir.join("new[1].txt"), b"staged content\n").unwrap();
    fs::write(dir.join("new1.txt"), b"also staged\n").unwrap();
    let service = RepositoryService::new();
    let repo = open(&service, dir);
    let act = |direction, scope| {
        let snapshot = service.commit_context(&repo, &repo.root).unwrap().snapshot;
        let status = service
            .worktree_stage(&repo, &repo.root, direction, scope, &snapshot, |_| {
                panic!("the index was not locked")
            })
            .unwrap();
        assert_eq!(status, service.worktree_status(&repo, &repo.root).unwrap());
        assert!(status.branch.oid.is_none());
        status.groups
    };
    assert_eq!(act(StageDirection::Stage, &StageScope::All).staged.len(), 2);
    // Neither HEAD nor the checkout has the selected index blob.
    fs::write(dir.join("new[1].txt"), b"working content\n").unwrap();
    let after = act(StageDirection::Unstage, &scope);
    if scope == StageScope::All {
        assert!(after.staged.is_empty());
        assert_eq!(after.untracked, vec![other, file]);
        assert!(index(dir).is_empty());
    } else {
        assert_eq!(after.staged.len(), 1);
        assert_eq!(after.staged[0].path, other);
        assert_eq!(after.untracked, vec![file]);
        assert_eq!(git(dir, &["show", ":new1.txt"]), b"also staged\n");
    }
    assert!(after.unstaged.is_empty());
    assert_eq!(
        fs::read(dir.join("new[1].txt")).unwrap(),
        b"working content\n"
    );
    assert_eq!(fs::read(dir.join("new1.txt")).unwrap(), b"also staged\n");
}

#[test]
fn file_actions_move_both_paths_of_a_reviewed_rename_and_no_other_path() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let before = index(&dir);
    fs::rename(dir.join("tracked.txt"), dir.join("renamed[1].txt")).unwrap();
    fs::write(dir.join("renamed1.txt"), b"not selected\n").unwrap();
    // Intent-to-add lets porcelain report the worktree rename as a pair.
    git(
        &dir,
        &["--literal-pathspecs", "add", "-N", "--", "renamed[1].txt"],
    );
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let name = GitPath::from("renamed[1].txt");
    let original = GitPath::from("tracked.txt");
    let sibling = GitPath::from("renamed1.txt");
    let scope = StageScope::File(name.clone());
    let assert_rename = |changes: &[evolgit_git::status::FileChange]| {
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert_eq!(changes[0].kind, ChangeKind::Renamed);
        assert_eq!(changes[0].path, name);
        assert_eq!(changes[0].original_path.as_ref(), Some(&original));
    };
    let apply = |direction| {
        let snapshot = service.commit_context(&repo, &repo.root).unwrap().snapshot;
        let status = service
            .worktree_stage(&repo, &repo.root, direction, &scope, &snapshot, |_| {
                panic!("the index was not locked")
            })
            .unwrap();
        assert_eq!(status, service.worktree_status(&repo, &repo.root).unwrap());
        assert!(!dir.join("tracked.txt").exists());
        assert_eq!(fs::read(dir.join("renamed[1].txt")).unwrap(), b"base\n");
        assert_eq!(
            fs::read(dir.join("renamed1.txt")).unwrap(),
            b"not selected\n"
        );
        status.groups
    };
    assert_rename(
        &service
            .worktree_status(&repo, &repo.root)
            .unwrap()
            .groups
            .unstaged,
    );
    let staged = apply(StageDirection::Stage);
    assert_rename(&staged.staged);
    assert!(staged.unstaged.is_empty());
    assert_eq!(staged.untracked, vec![sibling.clone()]);
    assert_eq!(git(&dir, &["ls-files", "-z"]), b"renamed[1].txt\0");
    assert_eq!(git(&dir, &["show", ":renamed[1].txt"]), b"base\n");
    let unstaged = apply(StageDirection::Unstage);
    assert!(unstaged.staged.is_empty());
    assert_eq!(unstaged.unstaged.len(), 1);
    assert_eq!(unstaged.unstaged[0].path, original);
    assert_eq!(unstaged.unstaged[0].kind, ChangeKind::Deleted);
    assert_eq!(unstaged.untracked, vec![sibling, name]);
    assert_eq!(index(&dir), before);
}

#[test]
fn conflicted_and_untracked_files_are_stage_only_and_clean_files_are_refused() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    fs::write(dir.join("clean.txt"), b"unchanged\n").unwrap();
    git(&dir, &["add", "clean.txt"]);
    git(&dir, &["commit", "-m", "clean file"]);
    git(&dir, &["switch", "-c", "side"]);
    fs::write(dir.join("tracked.txt"), b"side\n").unwrap();
    git(&dir, &["commit", "-am", "side change"]);
    git(&dir, &["switch", "main"]);
    fs::write(dir.join("tracked.txt"), b"main\n").unwrap();
    git(&dir, &["commit", "-am", "main change"]);
    let merge = git_output(&dir, &["merge", "side"]);
    assert_eq!(merge.status.code(), Some(1));
    fs::write(dir.join("tracked.txt"), b"resolved\n").unwrap();
    fs::write(dir.join("untracked.txt"), b"new\n").unwrap();
    let index_file = dir.join(".git/index");
    let before = fs::read(&index_file).unwrap();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let apply = |direction, path: &str| {
        let snapshot = service.commit_context(&repo, &repo.root).unwrap().snapshot;
        service.worktree_stage(
            &repo,
            &repo.root,
            direction,
            &StageScope::File(GitPath::from(path)),
            &snapshot,
            |_| panic!("the index was not locked"),
        )
    };
    let status = service.worktree_status(&repo, &repo.root).unwrap();
    assert_eq!(status.groups.conflicted.len(), 1);
    assert_eq!(
        status.groups.conflicted[0].path,
        GitPath::from("tracked.txt")
    );
    assert_eq!(
        status.groups.untracked,
        vec![GitPath::from("untracked.txt")]
    );
    for (direction, path) in [
        (StageDirection::Unstage, "tracked.txt"),
        (StageDirection::Unstage, "untracked.txt"),
        (StageDirection::Stage, "clean.txt"),
        (StageDirection::Unstage, "clean.txt"),
    ] {
        assert_eq!(
            apply(direction, path).unwrap_err(),
            CoreError::InvalidPath {
                reason: "Path is not a change on the requested side of this worktree".into(),
            }
        );
        assert_eq!(fs::read(&index_file).unwrap(), before);
        assert_eq!(service.worktree_status(&repo, &repo.root).unwrap(), status);
        assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"resolved\n");
        assert_eq!(fs::read(dir.join("untracked.txt")).unwrap(), b"new\n");
        assert_eq!(fs::read(dir.join("clean.txt")).unwrap(), b"unchanged\n");
    }
    let resolved = apply(StageDirection::Stage, "tracked.txt").unwrap();
    assert_eq!(
        resolved,
        service.worktree_status(&repo, &repo.root).unwrap()
    );
    assert!(resolved.groups.conflicted.is_empty());
    assert_eq!(resolved.groups.staged.len(), 1);
    assert_eq!(resolved.groups.staged[0].path, GitPath::from("tracked.txt"));
    assert_eq!(resolved.groups.untracked, status.groups.untracked);
    assert_eq!(indexed_file(&dir), b"resolved\n");
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"resolved\n");
    assert_eq!(fs::read(dir.join("untracked.txt")).unwrap(), b"new\n");
    assert_eq!(fs::read(dir.join("clean.txt")).unwrap(), b"unchanged\n");
}

#[cfg(unix)]
#[test]
fn write_time_index_lock_is_reported_for_path_and_hunk_actions() {
    use common::write_executable;
    use evolgit_git::GitRunner;

    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let file = dir.join("tracked.txt");
    fs::write(&file, b"staged\n").unwrap();
    git(&dir, &["add", "tracked.txt"]);
    fs::write(&file, b"dirty\n").unwrap();
    let lock = dir.join(".git/index.lock");
    let wrapper = temp.path().join("git-with-late-lock");
    write_executable(
        &wrapper,
        &format!(
            "case \" $* \" in *' add '*|*' restore '*|*' apply '*) printf '%s' 'late writer' > '{}';; esac\nexec git \"$@\"",
            lock.display(),
        ),
    );
    let service = RepositoryService::with_runner(GitRunner::new().with_program(wrapper));
    let repo = open(&service, &dir);
    let path = GitPath::from("tracked.txt");
    let review = service
        .worktree_diff(&repo, &repo.root, DiffSide::Staged, &path)
        .unwrap()
        .hunk_review
        .unwrap();
    let snapshot = service.commit_context(&repo, &repo.root).unwrap().snapshot;
    let index_file = dir.join(".git/index");
    let before = fs::read(&index_file).unwrap();
    let lock = lock
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap()
        .join("index.lock");
    for (direction, scope, earlier_lock) in [
        (StageDirection::Stage, StageScope::All, false),
        (
            StageDirection::Unstage,
            StageScope::File(path.clone()),
            true,
        ),
        (
            StageDirection::Unstage,
            StageScope::Hunk {
                path,
                index: 0,
                review,
            },
            false,
        ),
    ] {
        if earlier_lock {
            fs::write(&lock, b"first writer").unwrap();
        }
        let mut attempts = Vec::new();
        let mut terminal = 0;
        let error = service
            .worktree_stage(
                &repo,
                &repo.root,
                direction,
                &scope,
                &snapshot,
                |event| match event {
                    StageEvent::WaitingForLock { attempt, path } => {
                        assert_eq!(path, lock);
                        assert_eq!(fs::read(path).unwrap(), b"first writer");
                        attempts.push((attempt.attempt, attempt.max));
                        fs::remove_file(path).unwrap();
                    }
                    StageEvent::Changed { .. } => panic!("unchanged working bytes"),
                    StageEvent::WriteLocked { path } => {
                        assert_eq!(path, lock);
                        assert_eq!(fs::read(path).unwrap(), b"late writer");
                        terminal += 1;
                    }
                },
            )
            .unwrap_err();
        assert_eq!(
            error,
            CoreError::IndexLocked {
                lock_path: lock.clone()
            }
        );
        assert_eq!(error.code(), "index_locked");
        assert_eq!(error.to_string(), format!("Another Git process holds the index lock {}. EvolGit does not remove it; wait for that process to finish, then retry", lock.display()));
        let expected = if earlier_lock { &[(1, 5)][..] } else { &[][..] };
        assert_eq!(attempts, expected);
        assert_eq!(terminal, 1);
        assert_eq!(fs::read(&lock).unwrap(), b"late writer");
        assert_eq!(fs::read(&index_file).unwrap(), before);
        assert_eq!(fs::read(&file).unwrap(), b"dirty\n");
        fs::remove_file(&lock).unwrap();
    }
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
            |_| {},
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
            |_| {},
        )
        .unwrap();
    assert_eq!(indexed_file(&dir), second.as_bytes());
    assert_eq!(stage.groups.staged[0].path, path);
    assert_eq!(stage.groups.unstaged[0].path, path);

    git(&dir, &["add", "-A"]);
    let staged_review = review(DiffSide::Staged, 0);
    let staged_snapshot = snapshot();
    fs::write(dir.join("tracked.txt"), &changed).unwrap();
    let unstage = service
        .worktree_stage(
            &repo,
            &repo.root,
            StageDirection::Unstage,
            &staged_review,
            &staged_snapshot,
            |_| {},
        )
        .unwrap();
    assert_eq!(indexed_file(&dir), second.as_bytes());
    assert_eq!(unstage, stage);
    assert_eq!(
        fs::read(dir.join("tracked.txt")).unwrap(),
        changed.as_bytes()
    );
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
            |event| {
                let StageEvent::WaitingForLock { attempt, path } = event else {
                    panic!("expected a preflight wait");
                };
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
            |event| {
                let StageEvent::WaitingForLock { attempt, path } = event else {
                    panic!("expected a preflight wait");
                };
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
            |event| {
                let StageEvent::WaitingForLock { attempt, path } = event else {
                    panic!("expected a preflight wait");
                };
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

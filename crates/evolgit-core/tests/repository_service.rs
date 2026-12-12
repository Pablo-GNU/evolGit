mod common;

use common::{git, git_output, linked, TempDir};
use evolgit_core::{CoreError, LocationCheck, RepositoryKind, RepositoryService};
use evolgit_git::{
    path::GitPath,
    status::{AheadBehind, BranchHead, ChangeKind, ConflictKind},
    worktree::WorktreeKind,
    GitRunner,
};
use std::{
    collections::BTreeMap,
    fs::{self, File, FileTimes},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn text(path: &Path) -> &str {
    path.to_str()
        .unwrap_or_else(|| panic!("fixture path is not UTF-8: {path:?}"))
}

fn assert_git_path(actual: &GitPath, expected: &Path) {
    let canonicalize =
        |path: &Path| fs::canonicalize(path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
    let actual = actual
        .to_path_buf()
        .unwrap_or_else(|error| panic!("{actual:?}: {error}"));
    assert_eq!(canonicalize(&actual), canonicalize(expected));
}

#[test]
fn opens_main_subdirectory_and_linked_roots() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let subdir = main.join("nested dir");
    fs::create_dir(&subdir).unwrap();
    let topic = linked(&main, "topic");
    let service = RepositoryService::new();
    let main_repo = service.open_repository(text(&subdir)).unwrap();
    assert_eq!(main_repo.kind, RepositoryKind::Normal);
    assert!(!main_repo.is_linked_worktree);
    assert!(main_repo.git.supports_worktree_list_z);
    assert_git_path(&main_repo.root, &main);
    assert_git_path(&main_repo.common_dir, &main.join(".git"));

    let topic_repo = service.open_repository(text(&topic)).unwrap();
    assert_eq!(topic_repo.kind, RepositoryKind::Normal);
    assert!(topic_repo.is_linked_worktree);
    assert_git_path(&topic_repo.root, &topic);
    assert_eq!(topic_repo.common_dir, main_repo.common_dir);
    let listed = service.list_worktrees(&topic_repo).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|entry| entry.exists_on_disk));
    assert_eq!(
        listed.iter().filter(|entry| entry.is_selected_root).count(),
        1
    );
    let selected = listed.iter().find(|entry| entry.is_selected_root).unwrap();
    assert_eq!(selected.worktree.kind, WorktreeKind::Linked);
    assert_eq!(selected.worktree.path, topic_repo.root);
}

#[test]
fn keeps_two_linked_worktrees_separate_with_rename_and_untracked() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let first = linked(&main, "first");
    let second = linked(&main, "second");
    git(&first, &["mv", "tracked.txt", "renamed file.txt"]);
    fs::write(second.join("tracked.txt"), "changed only here\n").unwrap();
    fs::write(second.join("new file.txt"), "untracked\n").unwrap();

    let service = RepositoryService::new();
    let repo = service.open_repository(text(&main)).unwrap();
    let entries = service.list_worktrees(&repo).unwrap();
    assert_eq!(entries.len(), 3);
    let status = |branch: &str| {
        let reference = format!("refs/heads/{branch}");
        let entry = entries
            .iter()
            .find(|entry| entry.worktree.branch.as_deref() == Some(reference.as_str()))
            .unwrap();
        let status = service
            .worktree_status(&repo, &entry.worktree.path)
            .unwrap();
        assert_eq!(&status.entry, entry);
        status
    };
    let first = status("first");
    assert_eq!(first.branch.head, BranchHead::Named("first".into()));
    assert_eq!(first.branch.upstream, None);
    assert_eq!(first.branch.ahead_behind, None);
    assert_eq!(first.groups.staged.len(), 1);
    let rename = &first.groups.staged[0];
    assert_eq!(rename.kind, ChangeKind::Renamed);
    assert_eq!(rename.path.as_bytes(), b"renamed file.txt");
    assert_eq!(
        rename.original_path.as_ref().unwrap().as_bytes(),
        b"tracked.txt"
    );
    assert!(first.groups.unstaged.is_empty() && first.groups.untracked.is_empty());

    let second = status("second");
    assert_eq!(second.branch.head, BranchHead::Named("second".into()));
    assert!(second.groups.staged.is_empty());
    assert_eq!(second.groups.unstaged.len(), 1);
    assert_eq!(second.groups.unstaged[0].path.as_bytes(), b"tracked.txt");
    assert_eq!(second.groups.untracked, [GitPath::from("new file.txt")]);
}

#[test]
fn reports_detached_head() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    git(&main, &["switch", "--detach"]);
    let service = RepositoryService::new();
    let repo = service.open_repository(text(&main)).unwrap();
    let status = service.worktree_status(&repo, &repo.root).unwrap();
    assert_eq!(status.branch.head, BranchHead::Detached);
    assert!(status.branch.upstream.is_none());
    assert!(status.entry.worktree.detached);
}

#[test]
fn reports_upstream_divergence_and_merge_conflict() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let topic = linked(&main, "topic");
    fs::write(main.join("tracked.txt"), "main change\n").unwrap();
    git(&main, &["commit", "-am", "main change"]);
    fs::write(topic.join("tracked.txt"), "topic change\n").unwrap();
    git(&topic, &["commit", "-am", "topic change"]);
    git(&topic, &["branch", "--set-upstream-to=main"]);
    let merge = git_output(&topic, &["merge", "--no-edit", "main"]);
    assert_eq!(merge.status.code(), Some(1));

    let service = RepositoryService::new();
    let repo = service.open_repository(text(&topic)).unwrap();
    let status = service.worktree_status(&repo, &repo.root).unwrap();
    assert_eq!(status.branch.upstream.as_deref(), Some("main"));
    assert_eq!(
        status.branch.ahead_behind,
        Some(AheadBehind {
            ahead: 1,
            behind: 1
        })
    );
    assert_eq!(status.groups.conflicted.len(), 1);
    assert_eq!(status.groups.conflicted[0].kind, ConflictKind::BothModified);
    assert_eq!(status.groups.conflicted[0].path.as_bytes(), b"tracked.txt");
    assert!(status.groups.staged.is_empty() && status.groups.unstaged.is_empty());
}

#[test]
fn reports_prunable_and_missing_after_revalidation() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let topic = linked(&main, "topic");
    let service = RepositoryService::new();
    let repo = service.open_repository(text(&main)).unwrap();
    let initial = service.list_worktrees(&repo).unwrap();
    let initial_topic = initial
        .iter()
        .find(|entry| !entry.is_selected_root)
        .unwrap();
    assert!(initial_topic.exists_on_disk);
    fs::remove_dir_all(&topic).unwrap();
    assert_eq!(
        service
            .worktree_status(&repo, &initial_topic.worktree.path)
            .unwrap_err(),
        CoreError::WorktreeMissing {
            path: initial_topic.worktree.path.clone()
        }
    );
    let listed = service.list_worktrees(&repo).unwrap();
    let missing = listed.iter().find(|entry| !entry.is_selected_root).unwrap();
    assert_eq!(missing.worktree.path, initial_topic.worktree.path);
    assert!(missing.worktree.prunable.is_some());
    assert!(!missing.exists_on_disk);
}

#[test]
fn rejects_an_unrelated_checkout_created_at_a_deleted_worktree_path() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let topic = linked(&main, "topic");
    let service = RepositoryService::new();
    let repo = service.open_repository(text(&main)).unwrap();
    let listed = service.list_worktrees(&repo).unwrap();
    let previous = listed.iter().find(|entry| !entry.is_selected_root).unwrap();
    fs::remove_dir_all(&topic).unwrap();
    git(
        temp.path(),
        &["init", "--template=", "-b", "other", text(&topic)],
    );
    fs::write(topic.join("other.txt"), "base\n").unwrap();
    git(&topic, &["add", "other.txt"]);
    git(&topic, &["commit", "-m", "other"]);
    fs::write(topic.join("other.txt"), "changed\n").unwrap();
    let before = file_snapshot(&topic);
    assert_eq!(
        service
            .worktree_status(&repo, &previous.worktree.path)
            .unwrap_err(),
        CoreError::WorktreeMissing {
            path: previous.worktree.path.clone()
        }
    );
    assert_eq!(file_snapshot(&topic), before);
}

#[test]
fn a_location_check_answers_what_open_would_do_and_writes_nothing() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let nested = main.join("nested dir");
    fs::create_dir(&nested).unwrap();
    let topic = linked(&main, "topic");
    let topic_nested = topic.join("nested dir");
    fs::create_dir(&topic_nested).unwrap();
    git(temp.path(), &["init", "--template=", "--bare", "bare.git"]);
    let bare = temp.path().join("bare.git");
    let service = RepositoryService::new();
    let before = file_snapshot(temp.path());

    // The repository's own folder: Open registers it.
    let LocationCheck::Repository(root) = service.check_location(text(&main)).unwrap() else {
        panic!("the main checkout is a repository folder")
    };
    assert!(!root.is_linked_worktree);
    assert_git_path(&root.root, &main);
    assert_git_path(&root.common_dir, &main.join(".git"));

    // A folder below it resolves to the toplevel, and a trailing separator
    // still names the folder itself.
    let LocationCheck::Subfolder(from_subfolder) = service.check_location(text(&nested)).unwrap()
    else {
        panic!("a folder below the main checkout is a subfolder")
    };
    assert_git_path(&from_subfolder.root, &main);
    assert!(matches!(
        service.check_location(text(&main.join(""))).unwrap(),
        LocationCheck::Repository(_)
    ));

    // A linked worktree's own folder is its root, not the main checkout's.
    let LocationCheck::Repository(worktree) = service.check_location(text(&topic)).unwrap() else {
        panic!("a linked worktree folder is a repository folder")
    };
    assert!(worktree.is_linked_worktree);
    assert_git_path(&worktree.root, &topic);
    assert_git_path(&worktree.common_dir, &main.join(".git"));
    let LocationCheck::Subfolder(inside) = service.check_location(text(&topic_nested)).unwrap()
    else {
        panic!("a folder inside a linked worktree is a subfolder")
    };
    assert_git_path(&inside.root, &topic);

    // A bare repository is its own root.
    let LocationCheck::Repository(bare_repo) = service.check_location(text(&bare)).unwrap() else {
        panic!("a bare repository is a repository folder")
    };
    assert_eq!(bare_repo.kind, RepositoryKind::Bare);
    assert_eq!(bare_repo.root, bare_repo.common_dir);
    assert_git_path(&bare_repo.root, &bare);

    // A folder that is not a repository, a file, and a folder that is not there.
    assert_eq!(
        service.check_location(text(temp.path())).unwrap(),
        LocationCheck::NotARepository
    );
    assert_eq!(
        service
            .check_location(text(&main.join("tracked.txt")))
            .unwrap(),
        LocationCheck::NotARepository
    );
    assert_eq!(
        service
            .check_location(text(&main.join("not there")))
            .unwrap(),
        LocationCheck::Missing
    );

    // A malformed path is the same error `open_repository` reports, and Git's own
    // failures (a missing executable here) are not turned into a state.
    assert!(matches!(
        service.check_location("relative/path"),
        Err(CoreError::InvalidPath { .. })
    ));
    let program = temp.path().join("not-a-git-executable");
    let missing_git =
        RepositoryService::with_runner(GitRunner::new().with_program(program.clone()));
    assert_eq!(
        missing_git.check_location(text(&main)).unwrap_err(),
        CoreError::GitMissing { program }
    );

    // Checking is read-only, and it registers nothing: the same answer twice.
    assert!(matches!(
        service.check_location(text(&topic)).unwrap(),
        LocationCheck::Repository(_)
    ));
    assert_eq!(file_snapshot(temp.path()), before);
}

#[cfg(unix)]
#[test]
fn rejects_a_symlink_to_another_worktree_at_a_deleted_worktree_path() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let first = linked(&main, "first");
    let second = linked(&main, "second");
    fs::write(second.join("tracked.txt"), "changed in second\n").unwrap();
    let service = RepositoryService::new();
    let repo = service.open_repository(text(&main)).unwrap();
    let listed = service.list_worktrees(&repo).unwrap();
    let path_of = |branch: &str| {
        let reference = format!("refs/heads/{branch}");
        let entry = listed
            .iter()
            .find(|entry| entry.worktree.branch.as_deref() == Some(reference.as_str()))
            .unwrap();
        entry.worktree.path.clone()
    };
    let (first_path, second_path) = (path_of("first"), path_of("second"));

    fs::remove_dir_all(&first).unwrap();
    std::os::unix::fs::symlink(&second, &first).unwrap();

    assert_eq!(
        service.worktree_status(&repo, &first_path).unwrap_err(),
        CoreError::WorktreeMissing {
            path: first_path.clone()
        }
    );
    let after = service.list_worktrees(&repo).unwrap();
    let exists = |path: &GitPath| {
        after
            .iter()
            .find(|entry| &entry.worktree.path == path)
            .unwrap()
            .exists_on_disk
    };
    assert!(!exists(&first_path));
    assert!(exists(&second_path));
    assert!(after
        .iter()
        .filter(|entry| entry.worktree.path != first_path)
        .all(|entry| entry.exists_on_disk));
    let status = service.worktree_status(&repo, &second_path).unwrap();
    assert_eq!(status.groups.unstaged.len(), 1);
}

#[test]
fn separate_git_dir_primary_checkout_is_not_a_linked_worktree() {
    let temp = TempDir::new();
    let work = temp.path().join("separate work");
    let git_dir = temp.path().join("separate.git");
    git(
        temp.path(),
        &[
            "init",
            "--template=",
            "-b",
            "main",
            "--separate-git-dir",
            text(&git_dir),
            text(&work),
        ],
    );
    let service = RepositoryService::new();
    let repo = service.open_repository(text(&work)).unwrap();
    assert_eq!(repo.kind, RepositoryKind::Normal);
    assert!(!repo.is_linked_worktree);
    assert_git_path(&repo.common_dir, &git_dir);
}

#[test]
fn rejects_a_former_worktree_after_it_moves() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let topic = linked(&main, "topic");
    let service = RepositoryService::new();
    let repo = service.open_repository(text(&main)).unwrap();
    let listed = service.list_worktrees(&repo).unwrap();
    let previous = listed.iter().find(|entry| !entry.is_selected_root).unwrap();
    git(&main, &["worktree", "move", text(&topic), "../moved repo"]);
    fs::create_dir(&topic).unwrap();
    assert_eq!(
        service
            .worktree_status(&repo, &previous.worktree.path)
            .unwrap_err(),
        CoreError::PathOutsideRepository
    );
}

#[test]
fn opens_bare_repository_but_rejects_bare_status() {
    let temp = TempDir::new();
    git(temp.path(), &["init", "--template=", "--bare", "bare.git"]);
    let bare = temp.path().join("bare.git");
    let service = RepositoryService::new();
    let repo = service.open_repository(text(&bare)).unwrap();
    assert_eq!(repo.kind, RepositoryKind::Bare);
    assert!(!repo.is_linked_worktree);
    assert_git_path(&repo.root, &bare);
    assert_eq!(repo.root, repo.common_dir);
    let listed = service.list_worktrees(&repo).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].worktree.kind, WorktreeKind::Bare);
    assert!(listed[0].is_selected_root && listed[0].exists_on_disk);
    assert_eq!(
        service
            .worktree_status(&repo, &listed[0].worktree.path)
            .unwrap_err(),
        CoreError::BareRepositoryHasNoWorkTree
    );
}

#[test]
fn validates_paths_and_probes_git_before_checking_for_a_repository() {
    let temp = TempDir::new();
    let empty = temp.path();
    let service = RepositoryService::new();
    assert_eq!(
        service.open_repository(text(empty)).unwrap_err(),
        CoreError::NotARepository
    );
    let main = temp.committed_repo();
    for path in [main.join("nonexistent"), main.join("tracked.txt")] {
        assert!(matches!(
            service.open_repository(text(&path)),
            Err(CoreError::InvalidPath { .. })
        ));
    }
    let program = empty.join("not-a-git-executable");
    let service = RepositoryService::with_runner(GitRunner::new().with_program(program.clone()));
    assert_eq!(
        service.open_repository(text(empty)).unwrap_err(),
        CoreError::GitMissing { program }
    );
}

#[test]
fn rejects_unlisted_parents_subdirectories_and_dot_dot_aliases() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let subdir = main.join("existing");
    fs::create_dir(&subdir).unwrap();
    let service = RepositoryService::new();
    let repo = service.open_repository(text(&main)).unwrap();
    let alias = subdir.join("..");
    for path in [temp.path(), &subdir, &alias, Path::new("/tmp")] {
        assert_eq!(
            service
                .worktree_status(&repo, &GitPath::from(text(path)))
                .unwrap_err(),
            CoreError::PathOutsideRepository,
            "{path:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn rejects_unlisted_symlink_even_when_it_points_to_a_worktree() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let alias = temp.path().join("alias");
    std::os::unix::fs::symlink(&main, &alias).unwrap();
    let service = RepositoryService::new();
    let repo = service.open_repository(text(&main)).unwrap();
    assert_eq!(
        service
            .worktree_status(&repo, &GitPath::from(text(&alias)))
            .unwrap_err(),
        CoreError::PathOutsideRepository
    );
}

fn file_snapshot(root: &Path) -> BTreeMap<PathBuf, (bool, u64, SystemTime)> {
    fn walk(path: &Path, snapshot: &mut BTreeMap<PathBuf, (bool, u64, SystemTime)>) {
        let metadata =
            fs::symlink_metadata(path).unwrap_or_else(|error| panic!("stat {path:?}: {error}"));
        let mtime = metadata
            .modified()
            .unwrap_or_else(|error| panic!("mtime {path:?}: {error}"));
        snapshot.insert(path.into(), (metadata.is_dir(), metadata.len(), mtime));
        if metadata.is_dir() {
            let entries =
                fs::read_dir(path).unwrap_or_else(|error| panic!("read dir {path:?}: {error}"));
            for entry in entries {
                let entry = entry.unwrap_or_else(|error| panic!("entry in {path:?}: {error}"));
                walk(&entry.path(), snapshot);
            }
        }
    }
    let mut snapshot = BTreeMap::new();
    walk(root, &mut snapshot);
    snapshot
}

fn ref_snapshot(roots: &[&Path]) -> Vec<(Vec<u8>, Vec<u8>)> {
    roots
        .iter()
        .map(|root| {
            (
                git(root, &["for-each-ref"]),
                git(root, &["rev-parse", "HEAD"]),
            )
        })
        .collect()
}

#[test]
fn inspection_preserves_files_indexes_and_refs_even_with_a_stale_index() {
    let temp = TempDir::new();
    let main = temp.committed_repo();
    let first = linked(&main, "first");
    let second = linked(&main, "second");
    File::options()
        .write(true)
        .open(first.join("tracked.txt"))
        .unwrap()
        .set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1_234_567_890)))
        .unwrap();
    // Same file contents, but the cached stat data no longer matches.
    let stale = || git(&first, &["diff-files", "--name-only", "--", "tracked.txt"]);
    assert_eq!(stale(), b"tracked.txt\n");
    let roots = [&*main, &*first, &*second];
    let before_refs = ref_snapshot(&roots);
    let before_files = file_snapshot(temp.path());

    let service = RepositoryService::new();
    let repo = service.open_repository(text(&main)).unwrap();
    let worktrees = service.list_worktrees(&repo).unwrap();
    assert_eq!(worktrees.len(), roots.len());
    for entry in worktrees {
        let status = service
            .worktree_status(&repo, &entry.worktree.path)
            .unwrap();
        let branch = entry
            .worktree
            .branch
            .as_deref()
            .unwrap()
            .strip_prefix("refs/heads/")
            .unwrap();
        assert_eq!(status.branch.head, BranchHead::Named(branch.into()));
        assert!(status.groups.unstaged.is_empty());
    }

    assert_eq!(file_snapshot(temp.path()), before_files);
    assert_eq!(ref_snapshot(&roots), before_refs);
    assert_eq!(stale(), b"tracked.txt\n");
}

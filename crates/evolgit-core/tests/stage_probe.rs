//! Regression coverage for the independent T3 staging probes.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use common::{git, linked, TempDir};
use evolgit_core::{
    CommitEvent, CommitResult, CoreError, DiffContent, DiffSide, Repository, RepositoryService,
    StageDirection::{self, Stage, Unstage},
    StageScope, WorktreeDiff, WorktreeStatus, WriteSnapshot,
};
use evolgit_git::{path::GitPath, CancelToken, CommitPlan};

fn open(service: &RepositoryService, dir: &Path) -> Repository {
    service.open_repository(dir.to_str().unwrap()).unwrap()
}

fn index(dir: &Path) -> Vec<u8> {
    git(dir, &["ls-files", "--stage", "-z"])
}

fn index_file(dir: &Path) -> PathBuf {
    let output = git(dir, &["rev-parse", "--absolute-git-dir"]);
    Path::new(std::str::from_utf8(&output).unwrap().trim_end()).join("index")
}

fn indexed_tracked(dir: &Path) -> Vec<u8> {
    git(dir, &["show", ":tracked.txt"])
}

fn hunk(diff: &WorktreeDiff, index: usize) -> StageScope {
    StageScope::Hunk {
        path: diff.path.clone(),
        index,
        review: diff.hunk_review.clone().unwrap(),
    }
}

struct Checkout<'a> {
    service: &'a RepositoryService,
    repo: &'a Repository,
    root: &'a GitPath,
}

impl<'a> Checkout<'a> {
    fn primary(service: &'a RepositoryService, repo: &'a Repository) -> Self {
        Self {
            service,
            repo,
            root: &repo.root,
        }
    }

    fn status(&self) -> WorktreeStatus {
        self.service.worktree_status(self.repo, self.root).unwrap()
    }

    fn snapshot(&self) -> WriteSnapshot {
        self.service
            .commit_context(self.repo, self.root)
            .unwrap()
            .snapshot
    }

    fn diff(&self, side: DiffSide, path: &str) -> WorktreeDiff {
        self.service
            .worktree_diff(self.repo, self.root, side, &GitPath::from(path))
            .unwrap()
    }

    fn apply(&self, direction: StageDirection, scope: &StageScope) -> WorktreeStatus {
        let status = self.reviewed(direction, scope, &self.snapshot()).unwrap();
        assert_eq!(status, self.status());
        status
    }

    fn reviewed(
        &self,
        direction: StageDirection,
        scope: &StageScope,
        snapshot: &WriteSnapshot,
    ) -> Result<WorktreeStatus, CoreError> {
        self.service
            .worktree_stage(self.repo, self.root, direction, scope, snapshot, |_| {
                panic!("the index was not locked")
            })
    }
}

// A literal '*' in a filename cannot be created on Windows.
#[cfg(unix)]
#[test]
fn p1_bulk_stage_matches_git_add_all_without_touching_worktree_bytes() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    fs::write(dir.join("deleted.txt"), b"delete me\n").unwrap();
    git(&dir, &["add", "--", "deleted.txt"]);
    git(&dir, &["commit", "-m", "a file to delete"]);
    git(
        temp.path(),
        &[
            "clone",
            "--local",
            "--template=",
            "-c",
            "core.autocrlf=false",
            dir.to_str().unwrap(),
            "twin",
        ],
    );
    let twin = temp.path().join("twin");
    let head_index = index(&twin);
    let files = [
        ("tracked.txt", "modified\n"),
        ("has space.txt", "new with space\n"),
        ("*.txt", "literal wildcard\n"),
    ];
    for worktree in [&dir, &twin] {
        for (path, text) in files {
            fs::write(worktree.join(path), text).unwrap();
        }
        fs::remove_file(worktree.join("deleted.txt")).unwrap();
    }
    git(&twin, &["add", "-A"]);

    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let checkout = Checkout::primary(&service, &repo);
    for (direction, expected_index) in [(Stage, index(&twin)), (Unstage, head_index)] {
        checkout.apply(direction, &StageScope::All);
        assert_eq!(index(&dir), expected_index, "{direction:?}");
        for (path, text) in files {
            assert_eq!(fs::read(dir.join(path)).unwrap(), text.as_bytes());
        }
        assert!(!dir.join("deleted.txt").exists());
    }
}

#[cfg(unix)]
#[test]
fn p2_stage_file_does_not_expand_a_literal_star() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let head_index = index(&dir);
    fs::write(dir.join("tracked.txt"), b"not selected\n").unwrap();
    fs::write(dir.join("*.txt"), b"selected\n").unwrap();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let checkout = Checkout::primary(&service, &repo);
    let name = GitPath::from("*.txt");
    let scope = StageScope::File(name.clone());

    let staged = checkout.apply(Stage, &scope).groups.staged;
    assert_eq!(staged.len(), 1);
    assert_eq!(staged[0].path, name);
    assert_eq!(git(&dir, &["show", ":*.txt"]), b"selected\n");
    assert_eq!(indexed_tracked(&dir), b"base\n");
    let status = checkout.apply(Unstage, &scope);
    assert_eq!(status.groups.untracked, vec![name]);
    assert_eq!(index(&dir), head_index);
    assert_eq!(fs::read(dir.join("*.txt")).unwrap(), b"selected\n");
    assert_eq!(
        fs::read(dir.join("tracked.txt")).unwrap(),
        b"not selected\n"
    );
}

#[test]
fn p3_hunks_can_be_staged_and_unstaged_one_at_a_time() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let file = dir.join("tracked.txt");
    let lines = |edited: &[u32]| -> String {
        (1..=40)
            .map(|n| {
                if edited.contains(&n) {
                    format!("changed {n:02}\n")
                } else {
                    format!("line {n:02}\n")
                }
            })
            .collect()
    };
    fs::write(&file, lines(&[])).unwrap();
    git(&dir, &["commit", "-am", "40-line base"]);
    let working = lines(&[3, 20, 37]);
    fs::write(&file, &working).unwrap();
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let checkout = Checkout::primary(&service, &repo);
    for (direction, side, count, selected, staged) in [
        (Stage, DiffSide::Unstaged, 3, 1, &[20][..]),
        (Stage, DiffSide::Unstaged, 2, 0, &[3, 20][..]),
        (Unstage, DiffSide::Staged, 2, 0, &[20][..]),
        (Unstage, DiffSide::Staged, 1, 0, &[][..]),
    ] {
        let diff = checkout.diff(side, "tracked.txt");
        assert!(matches!(&diff.content, DiffContent::Patch { hunks, .. } if hunks.len() == count));
        checkout.apply(direction, &hunk(&diff, selected));
        assert_eq!(indexed_tracked(&dir), lines(staged).as_bytes());
        assert_eq!(fs::read(&file).unwrap(), working.as_bytes());
    }
    git(&dir, &["diff", "--cached", "--quiet"]);
}

#[test]
fn p4_stale_hunk_reviews_and_external_index_drift_do_not_write() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let file = dir.join("tracked.txt");
    let index = index_file(&dir);
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let checkout = Checkout::primary(&service, &repo);
    let refuse = |case, direction, scope: StageScope, snapshot: &WriteSnapshot| {
        let before = fs::read(&index).unwrap();
        let working = fs::read(&file).unwrap();
        let error = checkout.reviewed(direction, &scope, snapshot).unwrap_err();
        assert_eq!(error.code(), "stale_snapshot", "{case}");
        assert_eq!(fs::read(&index).unwrap(), before, "{case}");
        assert_eq!(fs::read(&file).unwrap(), working, "{case}");
    };

    fs::write(&file, b"reviewed\n").unwrap();
    let diff = checkout.diff(DiffSide::Unstaged, "tracked.txt");
    let before_edit = checkout.snapshot();
    let status = checkout.status();
    fs::write(&file, b"changed after review\n").unwrap();
    assert_eq!(checkout.status(), status);
    refuse(
        "same status after edit",
        Stage,
        hunk(&diff, 0),
        &before_edit,
    );

    let diff = checkout.diff(DiffSide::Unstaged, "tracked.txt");
    let snapshot = checkout.snapshot();
    refuse("hunk out of range", Stage, hunk(&diff, 1), &snapshot);
    for (case, review) in [
        ("forged review", "forged".to_owned()),
        (
            "one extra character",
            format!("{}x", diff.hunk_review.as_ref().unwrap()),
        ),
    ] {
        let scope = StageScope::Hunk {
            path: diff.path.clone(),
            index: 0,
            review,
        };
        refuse(case, Stage, scope, &snapshot);
    }
    git(&dir, &["add", "--", "tracked.txt"]);
    // The patches match byte for byte; only the staged/unstaged side differs.
    assert_eq!(
        checkout.diff(DiffSide::Staged, "tracked.txt").content,
        diff.content
    );
    refuse("wrong side", Unstage, hunk(&diff, 0), &checkout.snapshot());
    refuse("external git add", Unstage, StageScope::All, &snapshot);
}

#[test]
fn p5_held_index_lock_preserves_everything_until_retry() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let index = index_file(&dir);
    let lock = index.with_file_name("index.lock");
    let file = dir.join("tracked.txt");
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let checkout = Checkout::primary(&service, &repo);
    for (direction, scope) in [
        (Stage, "all"),
        (Unstage, "all"),
        (Unstage, "file"),
        (Stage, "hunk"),
    ] {
        fs::write(&file, b"staged\n").unwrap();
        git(&dir, &["add", "--", "tracked.txt"]);
        fs::write(&file, b"working\n").unwrap();
        let scope = match scope {
            "all" => StageScope::All,
            "file" => StageScope::File(GitPath::from("tracked.txt")),
            "hunk" => hunk(&checkout.diff(DiffSide::Unstaged, "tracked.txt"), 0),
            _ => unreachable!(),
        };
        let before = fs::read(&index).unwrap();
        let snapshot = checkout.snapshot();
        fs::write(&lock, b"external writer").unwrap();
        let mut attempts = Vec::new();
        let error = service
            .worktree_stage(&repo, &repo.root, direction, &scope, &snapshot, |event| {
                let evolgit_core::repository::StageEvent::WaitingForLock { attempt, path } = event
                else {
                    panic!("expected a preflight wait");
                };
                assert_eq!(path, lock);
                attempts.push((attempt.attempt, attempt.max));
            })
            .unwrap_err();
        assert_eq!(error.code(), "index_locked", "{direction:?} {scope:?}");
        assert_eq!(
            error,
            CoreError::IndexLocked {
                lock_path: lock.clone()
            }
        );
        assert_eq!(attempts, [(1, 5), (2, 5), (3, 5), (4, 5), (5, 5)]);
        assert_eq!(fs::read(&lock).unwrap(), b"external writer");
        assert_eq!(fs::read(&index).unwrap(), before);
        assert_eq!(fs::read(&file).unwrap(), b"working\n");

        fs::remove_file(&lock).unwrap();
        let status = checkout.reviewed(direction, &scope, &snapshot).unwrap();
        assert_eq!(status, checkout.status());
        let expected = if direction == Stage {
            &b"working\n"[..]
        } else {
            b"base\n"
        };
        assert_eq!(indexed_tracked(&dir), expected);
        assert_eq!(fs::read(&file).unwrap(), b"working\n");
    }
}

#[test]
fn p6_unstage_all_accepts_an_empty_unborn_index() {
    let temp = TempDir::new();
    let dir = temp.path();
    git(dir, &["init", "--template=", "-b", "main"]);
    git(dir, &["read-tree", "--empty"]);
    let service = RepositoryService::new();
    let repo = open(&service, dir);
    let checkout = Checkout::primary(&service, &repo);
    let before = checkout.status();
    assert!(before.branch.oid.is_none());
    assert_eq!(checkout.apply(Unstage, &StageScope::All), before);
    assert!(index(dir).is_empty());
}

#[test]
fn p7_stage_and_commit_exclude_each_other_across_services() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    git(&dir, &["config", "user.name", "Core Test"]);
    git(&dir, &["config", "user.email", "core@example.invalid"]);
    git(&dir, &["config", "commit.gpgsign", "false"]);
    git(&dir, &["config", "core.hooksPath", ".git/hooks"]);
    let lock = index_file(&dir).with_file_name("index.lock");
    let file = dir.join("tracked.txt");
    let stager = RepositoryService::new();
    let committer = RepositoryService::new();
    let stage_repo = open(&stager, &dir);
    let commit_repo = open(&committer, &dir);
    let stage_checkout = Checkout::primary(&stager, &stage_repo);
    let commit_checkout = Checkout::primary(&committer, &commit_repo);

    for round in 1..=25 {
        fs::write(&file, format!("staged {round}\n")).unwrap();
        git(&dir, &["add", "--", "tracked.txt"]);
        fs::write(&file, format!("working {round}\n")).unwrap();
        let stage_snapshot = stage_checkout.snapshot();
        let commit_snapshot = commit_checkout.snapshot();
        let plan = CommitPlan {
            message: format!("round {round}"),
            ..CommitPlan::default()
        };
        fs::write(&lock, b"external writer").unwrap();
        let (stage_tx, commit_rx) = mpsc::channel();
        let (commit_tx, stage_rx) = mpsc::channel();
        let rendezvous = |tx: &Sender<()>, rx: &Receiver<()>, phase| {
            tx.send(())
                .unwrap_or_else(|error| panic!("round {round}, {phase}: {error}"));
            rx.recv_timeout(Duration::from_secs(5))
                .unwrap_or_else(|error| panic!("round {round}, {phase}: {error}"));
        };
        let waiters = AtomicUsize::new(0);
        // Both calls start together. The write guard stays held until the
        // peer returns or wrongly reaches the lock callback as well.
        let wait_for_peer = |tx: &Sender<()>, rx: &Receiver<()>| {
            waiters.fetch_add(1, Ordering::SeqCst);
            rendezvous(tx, rx, "wait for peer to finish or observe the lock");
            assert_eq!(waiters.load(Ordering::SeqCst), 1, "round {round}");
            fs::remove_file(&lock).unwrap();
        };
        let (stage, commit) = thread::scope(|scope| {
            let stage = scope.spawn(|| {
                let (tx, rx) = (stage_tx, stage_rx);
                let mut waited = false;
                rendezvous(&tx, &rx, "start stage");
                let result = stager.worktree_stage(
                    &stage_repo,
                    &stage_repo.root,
                    Stage,
                    &StageScope::All,
                    &stage_snapshot,
                    |_| {
                        assert!(!waited, "round {round}");
                        waited = true;
                        wait_for_peer(&tx, &rx);
                    },
                );
                if !waited {
                    rendezvous(&tx, &rx, "stage returned without waiting");
                }
                result
            });
            let mut waited = false;
            rendezvous(&commit_tx, &commit_rx, "start commit");
            let commit = committer.commit_with_events(
                &commit_repo,
                &commit_repo.root,
                &plan,
                &commit_snapshot,
                &CancelToken::new(),
                |event| {
                    if matches!(event, CommitEvent::WaitingForLock { .. }) {
                        assert!(!waited, "round {round}");
                        waited = true;
                        wait_for_peer(&commit_tx, &commit_rx);
                    }
                },
            );
            if !waited {
                rendezvous(&commit_tx, &commit_rx, "commit returned without waiting");
            }
            (stage.join().unwrap(), commit)
        });
        match (stage, commit) {
            (Ok(status), Err(error)) => {
                assert_eq!(error.code(), "write_busy", "round {round}");
                assert_eq!(status, stage_checkout.status(), "round {round}");
            }
            (Err(error), Ok(report)) => {
                assert_eq!(error.code(), "write_busy", "round {round}");
                assert!(
                    matches!(report.result, CommitResult::Committed { .. }),
                    "round {round}: {report:?}"
                );
            }
            results => panic!("round {round}: expected exactly one writer, got {results:?}"),
        }
        git(&dir, &["fsck", "--no-dangling"]);
        git(&dir, &["status"]);
        assert!(!lock.exists(), "round {round}");
    }
}

#[test]
fn p8_linked_worktree_rejects_main_reviews_and_preserves_main_bytes() {
    let temp = TempDir::new();
    let dir = temp.committed_repo();
    let linked = linked(&dir, "topic");
    let bytes = b"identical working changes\n";
    for worktree in [&dir, &linked] {
        fs::write(worktree.join("tracked.txt"), bytes).unwrap();
    }
    let service = RepositoryService::new();
    let repo = open(&service, &dir);
    let topic = open(&service, &linked);
    let main = Checkout::primary(&service, &repo);
    let target = Checkout {
        root: &topic.root,
        ..main
    };
    let main_index = index_file(&dir);
    let linked_index = index_file(&linked);
    let main_before = fs::read(&main_index).unwrap();
    let linked_before = fs::read(&linked_index).unwrap();
    let main_diff = main.diff(DiffSide::Unstaged, "tracked.txt");
    let linked_diff = target.diff(DiffSide::Unstaged, "tracked.txt");
    assert_eq!(main_diff.content, linked_diff.content);
    let assert_main_unchanged = || {
        assert_eq!(fs::read(&main_index).unwrap(), main_before);
        assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), bytes);
    };

    for (scope, snapshot) in [
        (StageScope::All, main.snapshot()),
        (hunk(&main_diff, 0), target.snapshot()),
    ] {
        let error = target.reviewed(Stage, &scope, &snapshot).unwrap_err();
        assert_eq!(error.code(), "stale_snapshot", "{scope:?}");
        assert_eq!(fs::read(&linked_index).unwrap(), linked_before);
        assert_eq!(fs::read(linked.join("tracked.txt")).unwrap(), bytes);
        assert_main_unchanged();
    }

    target.apply(Stage, &hunk(&linked_diff, 0));
    assert_eq!(indexed_tracked(&linked), bytes);
    assert_main_unchanged();

    fs::write(linked.join("topic only.txt"), b"another change\n").unwrap();
    let status = target.apply(Stage, &StageScope::All);
    assert_eq!(status.groups.staged.len(), 2);
    assert_eq!(
        git(&linked, &["show", ":topic only.txt"]),
        b"another change\n"
    );
    assert_main_unchanged();

    target.apply(Unstage, &StageScope::All);
    git(&linked, &["diff", "--cached", "--quiet"]);
    assert_eq!(fs::read(linked.join("tracked.txt")).unwrap(), bytes);
    assert_eq!(
        fs::read(linked.join("topic only.txt")).unwrap(),
        b"another change\n"
    );
    assert_main_unchanged();
}

#[test]
fn p9_unstage_whole_new_file_hunk_on_born_and_unborn_branches() {
    for born in [false, true] {
        let temp = TempDir::new();
        let dir = if born {
            temp.committed_repo()
        } else {
            git(temp.path(), &["init", "--template=", "-b", "main"]);
            git(temp.path(), &["config", "core.autocrlf", "false"]);
            temp.path().to_path_buf()
        };
        let before = index(&dir);
        let file = dir.join("new.txt");
        let bytes = b"whole new file\nsecond line\n";
        fs::write(&file, bytes).unwrap();
        git(&dir, &["add", "--", "new.txt"]);
        let service = RepositoryService::new();
        let repo = open(&service, &dir);
        let checkout = Checkout::primary(&service, &repo);
        let diff = checkout.diff(DiffSide::Staged, "new.txt");
        assert!(matches!(&diff.content, DiffContent::Patch { hunks, .. } if hunks.len() == 1));
        let status = checkout.apply(Unstage, &hunk(&diff, 0));
        assert_eq!(status.branch.oid.is_some(), born);
        assert!(status.groups.staged.is_empty());
        assert_eq!(status.groups.untracked, vec![GitPath::from("new.txt")]);
        assert_eq!(index(&dir), before, "born: {born}");
        assert_eq!(fs::read(&file).unwrap(), bytes, "born: {born}");
    }
}

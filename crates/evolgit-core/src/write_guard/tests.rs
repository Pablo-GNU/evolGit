use super::*;
use evolgit_git::status::{BranchInfo, ChangeKind, StatusEntry, Submodule, Xy};
use std::{fs, thread, time::Duration};

const OID_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OID_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const OID_C: &str = "cccccccccccccccccccccccccccccccccccccccc";

fn report(oid: Option<&str>, entries: Vec<StatusEntry>) -> StatusReport {
    StatusReport {
        branch: BranchInfo {
            oid: oid.map(Into::into),
            head: BranchHead::Named("main".into()),
            ..BranchInfo::default()
        },
        entries,
        unknown_headers: vec![],
    }
}

fn staged(path: &str, mode: u32, oid: &str) -> StatusEntry {
    StatusEntry::Ordinary {
        xy: Xy {
            index: ChangeKind::Modified,
            worktree: ChangeKind::Unmodified,
        },
        submodule: Submodule::None,
        modes: [0o100644, mode, mode],
        oids: [OID_A.into(), oid.into()],
        path: path.into(),
    }
}

fn unstaged(path: &str) -> StatusEntry {
    StatusEntry::Ordinary {
        xy: Xy {
            index: ChangeKind::Unmodified,
            worktree: ChangeKind::Modified,
        },
        submodule: Submodule::None,
        modes: [0o100644, 0o100644, 0o100644],
        oids: [OID_A.into(), OID_A.into()],
        path: path.into(),
    }
}

fn snapshot(oid: Option<&str>, entries: Vec<StatusEntry>) -> WriteSnapshot {
    WriteSnapshot::from_status(&report(oid, entries))
}

fn paths(list: &[GitPath]) -> Vec<String> {
    list.iter().map(|path| path.to_string()).collect()
}

#[test]
fn identical_state_has_no_drift_whatever_the_order() {
    let before = snapshot(
        Some(OID_A),
        vec![
            staged("a.txt", 0o100644, OID_B),
            staged("b.txt", 0o100644, OID_B),
        ],
    );
    let after = snapshot(
        Some(OID_A),
        vec![
            staged("b.txt", 0o100644, OID_B),
            staged("a.txt", 0o100644, OID_B),
        ],
    );
    assert_eq!(before.drift(&after), None);
}

#[test]
fn unstaged_and_untracked_changes_are_not_drift() {
    let before = snapshot(Some(OID_A), vec![staged("a.txt", 0o100644, OID_B)]);
    let after = snapshot(
        Some(OID_A),
        vec![
            staged("a.txt", 0o100644, OID_B),
            unstaged("b.txt"),
            StatusEntry::Untracked {
                path: "c.txt".into(),
            },
        ],
    );
    assert_eq!(before.drift(&after), None);
}

#[test]
fn a_moved_head_reports_before_and_after() {
    let before = snapshot(Some(OID_A), vec![]);
    let after = snapshot(Some(OID_B), vec![]);
    let drift = before.drift(&after).unwrap();
    let change = drift.head.unwrap();
    assert_eq!(change.before.oid.as_deref(), Some(OID_A));
    assert_eq!(change.after.oid.as_deref(), Some(OID_B));
    assert!(drift.staged_added.is_empty() && drift.staged_removed.is_empty());
}

#[test]
fn a_born_branch_differs_from_an_unborn_one() {
    let unborn = snapshot(None, vec![]);
    let born = snapshot(Some(OID_A), vec![]);
    assert!(unborn.drift(&born).unwrap().head.is_some());
    assert_eq!(unborn.drift(&unborn), None);
}

#[test]
fn another_branch_at_the_same_commit_is_a_moved_head() {
    let before = snapshot(Some(OID_A), vec![]);
    let mut other = report(Some(OID_A), vec![]);
    other.branch.head = BranchHead::Named("topic".into());
    let drift = before.drift(&WriteSnapshot::from_status(&other)).unwrap();
    assert!(drift.head.is_some());
}

#[test]
fn staged_paths_added_removed_and_changed_are_named() {
    let before = snapshot(
        Some(OID_A),
        vec![
            staged("kept.txt", 0o100644, OID_B),
            staged("gone.txt", 0o100644, OID_B),
            staged("content.txt", 0o100644, OID_B),
            staged("mode.sh", 0o100644, OID_B),
        ],
    );
    let after = snapshot(
        Some(OID_A),
        vec![
            staged("kept.txt", 0o100644, OID_B),
            staged("content.txt", 0o100644, OID_C),
            staged("mode.sh", 0o100755, OID_B),
            staged("new.txt", 0o100644, OID_B),
        ],
    );
    let drift = before.drift(&after).unwrap();
    assert_eq!(drift.head, None);
    assert_eq!(paths(&drift.staged_added), ["new.txt"]);
    assert_eq!(paths(&drift.staged_removed), ["gone.txt"]);
    assert_eq!(paths(&drift.staged_changed), ["content.txt", "mode.sh"]);
}

#[test]
fn a_rename_source_is_part_of_the_staged_entry() {
    let rename = |from: &str| StatusEntry::Renamed {
        xy: Xy {
            index: ChangeKind::Renamed,
            worktree: ChangeKind::Unmodified,
        },
        submodule: Submodule::None,
        modes: [0o100644; 3],
        oids: [OID_A.into(), OID_B.into()],
        kind: evolgit_git::status::RenameKind::Renamed,
        score: 100,
        path: "to.txt".into(),
        original_path: from.into(),
    };
    let before = snapshot(Some(OID_A), vec![rename("one.txt")]);
    assert_eq!(before.drift(&before.clone()), None);
    let drift = before
        .drift(&snapshot(Some(OID_A), vec![rename("two.txt")]))
        .unwrap();
    assert_eq!(paths(&drift.staged_changed), ["to.txt"]);
}

const FAST: [Duration; 3] = [Duration::from_millis(2); 3];

fn lock_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "evolgit-guard-{}-{:?}",
        std::process::id(),
        thread::current().id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_free_lock_does_not_wait() {
    let lock = lock_dir().join("free.lock");
    assert_eq!(
        wait_for_index_lock(&lock, &FAST, &CancelToken::new()),
        LockWait::Free
    );
}

#[test]
fn a_lock_that_stays_is_reported_after_the_bounded_backoff_and_never_deleted() {
    let lock = lock_dir().join("held.lock");
    fs::write(&lock, "").unwrap();
    let start = std::time::Instant::now();
    assert_eq!(
        wait_for_index_lock(&lock, &FAST, &CancelToken::new()),
        LockWait::Held
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(lock.exists(), "the lock file must never be deleted");
    fs::remove_file(&lock).unwrap();
}

#[test]
fn a_lock_released_during_the_backoff_is_free() {
    let lock = lock_dir().join("released.lock");
    fs::write(&lock, "").unwrap();
    let release = lock.clone();
    let releaser = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        fs::remove_file(release).unwrap();
    });
    let backoff = [Duration::from_millis(20); 10];
    assert_eq!(
        wait_for_index_lock(&lock, &backoff, &CancelToken::new()),
        LockWait::Free
    );
    releaser.join().unwrap();
}

#[test]
fn cancel_ends_the_wait() {
    let lock = lock_dir().join("cancelled.lock");
    fs::write(&lock, "").unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let backoff = [Duration::from_secs(30); 3];
    let start = std::time::Instant::now();
    assert_eq!(
        wait_for_index_lock(&lock, &backoff, &cancel),
        LockWait::Cancelled
    );
    assert!(start.elapsed() < Duration::from_secs(5));
    fs::remove_file(&lock).unwrap();
}

#[test]
fn the_default_backoff_is_five_attempts_and_short() {
    assert_eq!(INDEX_LOCK_BACKOFF.len() + 1, 5);
    assert!(INDEX_LOCK_BACKOFF.iter().sum::<Duration>() <= Duration::from_secs(3));
}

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

/// A scratch directory for lock files, removed when dropped.
struct ScratchDir(std::path::PathBuf);

impl ScratchDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("evolgit-guard-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn lock(&self) -> std::path::PathBuf {
        self.0.join("index.lock")
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        assert!(removed.is_ok() || thread::panicking(), "{removed:?}");
    }
}

#[test]
fn a_free_lock_does_not_wait_or_report_an_attempt() {
    let dir = ScratchDir::new("free");
    let mut attempts = vec![];
    let wait = wait_for_index_lock_with(&dir.lock(), &FAST, &CancelToken::new(), |a| {
        attempts.push(a)
    });
    assert_eq!(wait, LockWait::Free);
    assert!(attempts.is_empty());
    assert_eq!(
        wait_for_index_lock(&dir.lock(), &FAST, &CancelToken::new()),
        LockWait::Free
    );
}

#[test]
fn a_lock_that_stays_is_reported_on_every_attempt_and_never_deleted() {
    let dir = ScratchDir::new("held");
    fs::write(dir.lock(), "").unwrap();
    let mut attempts = vec![];
    let wait = wait_for_index_lock_with(&dir.lock(), &FAST, &CancelToken::new(), |attempt| {
        attempts.push(attempt)
    });
    assert_eq!(wait, LockWait::Held);
    // The first check and one after each wait: backoff.len() + 1 attempts.
    let expected: Vec<_> = (1..=4)
        .map(|attempt| LockAttempt { attempt, max: 4 })
        .collect();
    assert_eq!(attempts, expected);
    assert!(dir.lock().exists(), "the lock file must never be deleted");
    assert_eq!(
        wait_for_index_lock(&dir.lock(), &FAST, &CancelToken::new()),
        LockWait::Held
    );
}

#[test]
fn a_lock_released_while_waiting_is_free_and_stops_the_reports() {
    let dir = ScratchDir::new("released");
    fs::write(dir.lock(), "").unwrap();
    let lock = dir.lock();
    let mut attempts = vec![];
    // Released by the second report, as another process finishing would.
    let wait = wait_for_index_lock_with(&lock, &FAST, &CancelToken::new(), |attempt| {
        attempts.push(attempt.attempt);
        if attempt.attempt == 2 {
            fs::remove_file(&lock).unwrap();
        }
    });
    assert_eq!(wait, LockWait::Free);
    assert_eq!(attempts, [1, 2]);
}

#[test]
fn cancel_ends_the_wait() {
    let dir = ScratchDir::new("cancelled");
    fs::write(dir.lock(), "").unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    // Cancelled before the first check: a long backoff is never slept.
    let backoff = [Duration::from_secs(30); 3];
    assert_eq!(
        wait_for_index_lock(&dir.lock(), &backoff, &cancel),
        LockWait::Cancelled
    );
}

#[test]
fn cancel_during_a_wait_ends_it_within_a_polling_step() {
    let dir = ScratchDir::new("cancel-mid-wait");
    fs::write(dir.lock(), "").unwrap();
    let cancel = CancelToken::new();
    let backoff = [Duration::from_secs(30); 3];
    // Cancelled by the first report, then the 30 s wait must not be slept through.
    let wait = wait_for_index_lock_with(&dir.lock(), &backoff, &cancel, |_| cancel.cancel());
    assert_eq!(wait, LockWait::Cancelled);
}

#[test]
fn the_default_backoff_is_five_attempts_and_short() {
    assert_eq!(INDEX_LOCK_BACKOFF.len() + 1, 5);
    assert!(INDEX_LOCK_BACKOFF.iter().sum::<Duration>() <= Duration::from_secs(3));
}

#[test]
fn index_changed_looks_only_at_the_staged_set() {
    let before = snapshot(Some(OID_A), vec![staged("a.txt", 0o100644, OID_B)]);
    let moved_head = snapshot(Some(OID_C), vec![staged("a.txt", 0o100644, OID_B)]);
    assert!(!before.drift(&moved_head).unwrap().index_changed());
    let restaged = snapshot(Some(OID_A), vec![staged("a.txt", 0o100644, OID_C)]);
    assert!(before.drift(&restaged).unwrap().index_changed());
    let added = snapshot(
        Some(OID_A),
        vec![
            staged("a.txt", 0o100644, OID_B),
            staged("b.txt", 0o100644, OID_B),
        ],
    );
    assert!(before.drift(&added).unwrap().index_changed());
}

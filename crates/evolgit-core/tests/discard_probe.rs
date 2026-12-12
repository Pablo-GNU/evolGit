//! Independent verifier probes for T4 Discard (system-temp repositories only).
#![allow(clippy::unwrap_used)]

use std::{fs, path::Path};

use super::discard_test_support as common;
use crate::{
    CoreError, DiffSide, DiscardAction, DiscardRequest, DiscardScope, Repository,
    RepositoryService, DISCARD_UNAVAILABLE_REASON,
};
use common::{git, git_output, linked, TempDir};
use evolgit_git::path::GitPath;

fn p(name: &str) -> GitPath {
    GitPath::from(name)
}
fn req(scope: DiscardScope, opt_in: bool) -> DiscardRequest {
    DiscardRequest {
        scope,
        delete_new_files: opt_in,
    }
}
fn open(dir: &Path) -> (RepositoryService, Repository) {
    let s = RepositoryService::new().with_discard_enabled_for_tests();
    let r = s.open_repository(dir.to_str().unwrap()).unwrap();
    (s, r)
}
fn raw_index(dir: &Path) -> Vec<u8> {
    fs::read(dir.join(".git/index")).unwrap()
}
fn ls(dir: &Path) -> Vec<u8> {
    git(dir, &["ls-files", "--stage", "-z"])
}
fn hunk(
    s: &RepositoryService,
    r: &Repository,
    side: DiffSide,
    file: &str,
    index: usize,
) -> DiscardScope {
    let d = s.worktree_diff(r, &r.root, side, &p(file)).unwrap();
    DiscardScope::Hunk {
        path: p(file),
        side,
        index,
        review: d.hunk_review.unwrap(),
    }
}
fn numbered() -> String {
    (1..=24).map(|n| format!("[{n:02}]\n")).collect()
}

#[test]
fn q1_preview_is_inert_and_reports_recovery_unavailable() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    fs::write(dir.join("tracked.txt"), "x\n").unwrap();
    fs::write(dir.join("u"), "u\n").unwrap();
    let (s, r) = open(&dir);
    let idx = raw_index(&dir);
    for scope in [
        DiscardScope::All,
        DiscardScope::File(p("tracked.txt")),
        hunk(&s, &r, DiffSide::Unstaged, "tracked.txt", 0),
    ] {
        for opt in [false, true] {
            let pv = s
                .worktree_discard_preview(&r, &r.root, &req(scope.clone(), opt))
                .unwrap();
            assert_eq!(pv.recovery_unavailable_reason, DISCARD_UNAVAILABLE_REASON);
        }
    }
    assert_eq!(raw_index(&dir), idx);
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"x\n");
    assert_eq!(fs::read(dir.join("u")).unwrap(), b"u\n");
}

#[test]
fn q2_partially_staged_unstaged_hunk_and_staged_hunk_refusal() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    let base = numbered();
    fs::write(dir.join("f"), &base).unwrap();
    git(&dir, &["add", "f"]);
    git(&dir, &["commit", "-m", "f"]);
    let staged = base.replace("[02]", "STAGED");
    fs::write(dir.join("f"), &staged).unwrap();
    git(&dir, &["add", "f"]);
    let both = staged
        .replace("[05]", "UNSTAGED_A")
        .replace("[20]", "UNSTAGED_B");
    fs::write(dir.join("f"), &both).unwrap();
    let (s, r) = open(&dir);
    let idx = raw_index(&dir);
    let sh = req(hunk(&s, &r, DiffSide::Staged, "f", 0), false);
    assert_eq!(
        s.worktree_discard_preview(&r, &r.root, &sh)
            .unwrap_err()
            .code(),
        "invalid_path"
    );
    assert_eq!(raw_index(&dir), idx);
    assert_eq!(fs::read(dir.join("f")).unwrap(), both.as_bytes());
    let uh = req(hunk(&s, &r, DiffSide::Unstaged, "f", 1), false);
    let pv = s.worktree_discard_preview(&r, &r.root, &uh).unwrap();
    assert_eq!(pv.steps.len(), 1);
    assert_eq!(pv.steps[0].action, DiscardAction::ReverseUnstagedHunk);
    let patch = pv.steps[0].patch.clone().unwrap();
    assert!(patch.contains("+UNSTAGED_B") && !patch.contains("UNSTAGED_A"));
    let res = s
        .worktree_discard(&r, &r.root, &uh, &pv.review, |_, _| {})
        .unwrap();
    assert!(res.failure.is_none());
    assert_eq!(res.effects[0].index_changed, Some(false));
    assert_eq!(
        fs::read_to_string(dir.join("f")).unwrap(),
        staged.replace("[05]", "UNSTAGED_A")
    );
    assert_eq!(
        raw_index(&dir),
        idx,
        "unstaged hunk must not write the index"
    );
}

#[cfg(unix)]
#[test]
fn q3_mode_change_hunk_scope() {
    use std::os::unix::fs::PermissionsExt;
    let t = TempDir::new();
    let dir = t.committed_repo();
    git(&dir, &["config", "core.fileMode", "true"]);
    let file = dir.join("m");
    let base = numbered();
    fs::write(&file, &base).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    git(&dir, &["add", "m"]);
    git(&dir, &["commit", "-m", "m"]);
    let edited = base.replace("[02]", "A").replace("[20]", "B");
    let (s, r) = open(&dir);
    for side in [DiffSide::Unstaged, DiffSide::Staged] {
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(&file, &edited).unwrap();
        if side == DiffSide::Staged {
            git(&dir, &["add", "m"]);
        }
        let rq = req(hunk(&s, &r, side, "m", 0), false);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        if side == DiffSide::Staged {
            git(&dir, &["add", "m"]);
        }
        let idx = raw_index(&dir);
        let error = s.worktree_discard_preview(&r, &r.root, &rq).unwrap_err();
        assert_eq!(error.code(), "invalid_path", "{side:?}");
        assert_eq!(
            error.to_string(),
            "Invalid path: Discard does not support this change or scope: m"
        );
        assert_eq!(raw_index(&dir), idx);
        assert_eq!(fs::read(&file).unwrap(), edited.as_bytes());
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }
}

#[test]
fn q4_file_discard_restores_deletions_and_staged_only_changes() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    for f in ["d1", "d2", "s"] {
        fs::write(dir.join(f), format!("{f} base\n")).unwrap();
    }
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "three"]);
    let head_ls = ls(&dir);
    fs::remove_file(dir.join("d1")).unwrap();
    git(&dir, &["rm", "-q", "d2"]);
    fs::write(dir.join("s"), "staged only\n").unwrap();
    git(&dir, &["add", "s"]);
    let (s, r) = open(&dir);
    for f in ["d1", "d2", "s"] {
        let rq = req(DiscardScope::File(p(f)), false);
        let pv = s.worktree_discard_preview(&r, &r.root, &rq).unwrap();
        assert_eq!(pv.steps[0].action, DiscardAction::RestoreHead);
        let res = s
            .worktree_discard(&r, &r.root, &rq, &pv.review, |_, _| {})
            .unwrap();
        assert!(res.failure.is_none());
        assert_eq!(
            fs::read(dir.join(f)).unwrap(),
            format!("{f} base\n").as_bytes()
        );
    }
    assert_eq!(ls(&dir), head_ls);
}

#[test]
fn q5_drift_of_head_scope_worktree_and_token_is_refused_without_writes() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    fs::write(dir.join("b"), "b base\n").unwrap();
    git(&dir, &["add", "b"]);
    git(&dir, &["commit", "-m", "b"]);
    let topic = linked(&dir, "probe-topic");
    fs::write(dir.join("tracked.txt"), "main edit\n").unwrap();
    fs::write(dir.join("b"), "b edit\n").unwrap();
    fs::write(topic.join("tracked.txt"), "topic edit\n").unwrap();
    let (s, r) = open(&dir);
    let wt = s.open_repository(topic.to_str().unwrap()).unwrap().root;
    let tg = String::from_utf8(git(&topic, &["rev-parse", "--absolute-git-dir"])).unwrap();
    let topic_index = Path::new(tg.trim_end()).join("index");
    let snap = |d: &Path| {
        (
            raw_index(&dir),
            fs::read(&topic_index).unwrap(),
            fs::read(d.join("tracked.txt")).unwrap(),
            fs::read(dir.join("b")).unwrap(),
            fs::read(topic.join("tracked.txt")).unwrap(),
        )
    };
    let a = req(DiscardScope::File(p("tracked.txt")), false);
    let pv = s.worktree_discard_preview(&r, &r.root, &a).unwrap();
    let before = snap(&dir);
    for (rq, wtp) in [
        (req(DiscardScope::File(p("b")), false), &r.root),
        (req(DiscardScope::All, false), &r.root),
        (req(DiscardScope::File(p("tracked.txt")), true), &r.root),
        (a.clone(), &wt),
    ] {
        assert_eq!(
            s.worktree_discard(&r, wtp, &rq, &pv.review, |_, _| {})
                .unwrap_err(),
            CoreError::StaleDiscardReview
        );
        assert_eq!(snap(&dir), before);
    }
    assert_eq!(
        s.worktree_discard(&r, &r.root, &a, "0000", |_, _| {})
            .unwrap_err(),
        CoreError::StaleDiscardReview
    );
    assert_eq!(
        s.worktree_discard(&r, &r.root, &a, "", |_, _| {})
            .unwrap_err(),
        CoreError::StaleDiscardReview
    );
    let tree = String::from_utf8(git(&dir, &["rev-parse", "HEAD^{tree}"])).unwrap();
    let c = String::from_utf8(git(
        &dir,
        &["commit-tree", "-p", "HEAD", "-m", "x", tree.trim()],
    ))
    .unwrap();
    git(&dir, &["update-ref", "HEAD", c.trim()]);
    assert_eq!(
        s.worktree_discard(&r, &r.root, &a, &pv.review, |_, _| {})
            .unwrap_err(),
        CoreError::StaleDiscardReview
    );
    assert_eq!(snap(&dir), before);
    fs::write(dir.join("tracked.txt"), "main EDIT\n").unwrap();
    let pv2 = s.worktree_discard_preview(&r, &r.root, &a).unwrap();
    fs::write(dir.join("tracked.txt"), "main edIT\n").unwrap();
    let before = snap(&dir);
    assert_eq!(
        s.worktree_discard(&r, &r.root, &a, &pv2.review, |_, _| {})
            .unwrap_err(),
        CoreError::StaleDiscardReview
    );
    assert_eq!(snap(&dir), before);
    let pv3 = s
        .worktree_discard_preview(&r, &r.root, &req(DiscardScope::All, true))
        .unwrap();
    s.worktree_discard(
        &r,
        &r.root,
        &req(DiscardScope::All, true),
        &pv3.review,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(
        fs::read(topic.join("tracked.txt")).unwrap(),
        b"topic edit\n"
    );
    assert_eq!(fs::read(&topic_index).unwrap(), before.1);
}

// Windows does not permit the wildcard and colon filenames in this probe.
#[cfg(unix)]
#[test]
fn q6_unusual_names_are_literal() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    let names = ["a b.txt", "*", "-rf", "[ab]", "a", ":(glob)x", "--", "?"];
    for n in names {
        fs::write(dir.join(n), format!("{n} base\n")).unwrap();
    }
    git(
        &dir,
        &[
            "--literal-pathspecs",
            "add",
            "--",
            "a b.txt",
            "*",
            "-rf",
            "[ab]",
            "a",
            ":(glob)x",
            "--",
            "?",
        ],
    );
    git(&dir, &["commit", "-m", "names"]);
    for n in names {
        fs::write(dir.join(n), format!("{n} edit\n")).unwrap();
    }
    for n in ["-x", "*u", "u1"] {
        fs::write(dir.join(n), "new\n").unwrap();
    }
    let (s, r) = open(&dir);
    for n in ["*", "-rf", "[ab]", ":(glob)x", "--", "?", "a b.txt"] {
        let rq = req(DiscardScope::File(p(n)), false);
        let pv = s.worktree_discard_preview(&r, &r.root, &rq).unwrap();
        assert_eq!(pv.steps[0].paths, [p(n)]);
        s.worktree_discard(&r, &r.root, &rq, &pv.review, |_, _| {})
            .unwrap();
        assert_eq!(
            fs::read(dir.join(n)).unwrap(),
            format!("{n} base\n").as_bytes(),
            "{n}"
        );
    }
    assert_eq!(fs::read(dir.join("a")).unwrap(), b"a edit\n");
    for (n, keep) in [("*u", ["u1", "-x"]), ("-x", ["u1", "u1"])] {
        let rq = req(DiscardScope::File(p(n)), true);
        let pv = s.worktree_discard_preview(&r, &r.root, &rq).unwrap();
        s.worktree_discard(&r, &r.root, &rq, &pv.review, |_, _| {})
            .unwrap();
        assert!(!dir.join(n).exists());
        assert!(keep.iter().all(|k| dir.join(k).exists()));
    }
}

#[cfg(unix)]
#[test]
fn q7_partial_failure_with_an_unwritable_directory() {
    use std::os::unix::fs::PermissionsExt;
    let t = TempDir::new();
    let dir = t.committed_repo();
    fs::create_dir(dir.join("ro")).unwrap();
    fs::write(dir.join("ro/f"), "ro base\n").unwrap();
    fs::write(dir.join("z"), "z base\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "ro"]);
    fs::write(dir.join("ro/f"), "ro edit\n").unwrap();
    fs::write(dir.join("z"), "z edit\n").unwrap();
    fs::write(dir.join("untracked"), "u\n").unwrap();
    fs::write(dir.join("staged-new"), "s\n").unwrap();
    git(&dir, &["add", "--", "staged-new"]);
    fs::set_permissions(dir.join("ro"), fs::Permissions::from_mode(0o555)).unwrap();
    let (s, r) = open(&dir);
    let rq = req(DiscardScope::All, true);
    let pv = s.worktree_discard_preview(&r, &r.root, &rq).unwrap();
    let res = s.worktree_discard(&r, &r.root, &rq, &pv.review, |_, _| {});
    fs::set_permissions(dir.join("ro"), fs::Permissions::from_mode(0o755)).unwrap();
    let res = res.unwrap();
    for e in &res.effects {
        let now = fs::read(dir.join(e.path.to_string())).ok();
        let changed = match e.path.to_string().as_str() {
            "ro/f" => now.as_deref() != Some(b"ro edit\n"),
            "z" => now.as_deref() != Some(b"z edit\n"),
            "untracked" => now.is_none(),
            _ => unreachable!(),
        };
        assert_eq!(e.worktree_changed, Some(changed), "{}", e.path);
    }
    assert_eq!(res.failure.unwrap().action, DiscardAction::RestoreHead);
    assert_eq!(
        res.effects.iter().map(|e| &e.path).collect::<Vec<_>>(),
        [&p("ro/f"), &p("z")]
    );
    assert_eq!(res.unattempted_paths, [p("staged-new"), p("untracked")]);
    assert_eq!(git(&dir, &["show", ":staged-new"]), b"s\n");
    assert_eq!(fs::read(dir.join("staged-new")).unwrap(), b"s\n");
    assert_eq!(fs::read(dir.join("untracked")).unwrap(), b"u\n");
}

#[test]
fn q8_hunk_never_deletes_a_file_and_lock_refuses_hunks() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    fs::remove_file(dir.join("tracked.txt")).unwrap();
    let (s, r) = open(&dir);
    let d = s
        .worktree_diff(&r, &r.root, DiffSide::Unstaged, &p("tracked.txt"))
        .unwrap();
    assert!(matches!(d.content, crate::DiffContent::Patch { .. }));
    let rq = req(
        DiscardScope::Hunk {
            path: p("tracked.txt"),
            side: DiffSide::Unstaged,
            index: 0,
            review: d.hunk_review.unwrap(),
        },
        true,
    );
    let before = raw_index(&dir);
    assert_eq!(
        s.worktree_discard_preview(&r, &r.root, &rq)
            .unwrap_err()
            .code(),
        "invalid_path"
    );
    assert!(!dir.join("tracked.txt").exists());
    assert_eq!(raw_index(&dir), before);
    git(&dir, &["checkout", "--", "tracked.txt"]);
    fs::write(dir.join("tracked.txt"), "").unwrap();
    let rq = req(hunk(&s, &r, DiffSide::Unstaged, "tracked.txt", 0), true);
    let pv = s.worktree_discard_preview(&r, &r.root, &rq).unwrap();
    let idx = raw_index(&dir);
    fs::write(dir.join(".git/index.lock"), "held").unwrap();
    let err = s
        .worktree_discard(&r, &r.root, &rq, &pv.review, |_, _| {})
        .unwrap_err();
    assert_eq!(err.code(), "index_locked");
    assert_eq!(fs::read(dir.join(".git/index.lock")).unwrap(), b"held");
    assert_eq!(raw_index(&dir), idx);
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"");
    fs::remove_file(dir.join(".git/index.lock")).unwrap();
    s.worktree_discard(&r, &r.root, &rq, &pv.review, |_, _| {})
        .unwrap();
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"base\n");
    fs::write(dir.join("n"), "n\n").unwrap();
    let rq = req(
        DiscardScope::Hunk {
            path: p("n"),
            side: DiffSide::Unstaged,
            index: 0,
            review: "x".into(),
        },
        true,
    );
    assert_eq!(
        s.worktree_discard_preview(&r, &r.root, &rq)
            .unwrap_err()
            .code(),
        "invalid_path"
    );
    assert!(dir.join("n").exists());
}

#[cfg(unix)]
#[test]
fn q9_nested_repo_symlink_and_ignored() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    fs::write(dir.join(".gitignore"), "ign\n").unwrap();
    git(&dir, &["add", ".gitignore"]);
    git(&dir, &["commit", "-m", "ign"]);
    fs::write(dir.join("ign"), "keep\n").unwrap();
    fs::create_dir(dir.join("nested")).unwrap();
    git(&dir.join("nested"), &["init", "-q"]);
    fs::write(dir.join("nested/inner"), "inner\n").unwrap();
    std::os::unix::fs::symlink("tracked.txt", dir.join("ln")).unwrap();
    fs::write(dir.join("tracked.txt"), "edit\n").unwrap();
    let (s, r) = open(&dir);
    let before = raw_index(&dir);
    let refused = s
        .worktree_discard_preview(&r, &r.root, &req(DiscardScope::All, true))
        .unwrap_err();
    assert_eq!(refused.code(), "invalid_path");
    assert_eq!(raw_index(&dir), before);
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"edit\n");
    assert_eq!(fs::read(dir.join("nested/inner")).unwrap(), b"inner\n");
    assert_eq!(
        fs::read_link(dir.join("ln")).unwrap(),
        Path::new("tracked.txt")
    );
    assert_eq!(fs::read(dir.join("ign")).unwrap(), b"keep\n");
    let pv = s
        .worktree_discard_preview(&r, &r.root, &req(DiscardScope::All, false))
        .unwrap();
    assert_eq!(pv.excluded_new_files, [p("ln"), p("nested/")]);
    assert_eq!(pv.steps.len(), 1);
    assert_eq!(pv.steps[0].paths, [p("tracked.txt")]);
    s.worktree_discard(
        &r,
        &r.root,
        &req(DiscardScope::All, false),
        &pv.review,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"base\n");
    assert!(dir.join("nested/inner").exists() && dir.join("ln").exists());
    assert_eq!(fs::read(dir.join("ign")).unwrap(), b"keep\n");
    let _ = git_output(&dir, &["status"]);
}

#[test]
fn default_service_refuses_reviewed_discard_even_with_deletion_opt_in() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    let tracked = dir.join("tracked.txt");
    let new = dir.join("new");
    fs::write(&tracked, b"edit\n").unwrap();
    git(&dir, &["add", "tracked.txt"]);
    fs::write(&new, b"new\n").unwrap();
    let lock = dir.join(".git/index.lock");
    let s = RepositoryService::new();
    let r = s.open_repository(dir.to_str().unwrap()).unwrap();
    let idx = raw_index(&dir);
    for scope in [
        DiscardScope::All,
        DiscardScope::File(p("new")),
        hunk(&s, &r, DiffSide::Staged, "tracked.txt", 0),
    ] {
        let rq = req(scope, true);
        let pv = s.worktree_discard_preview(&r, &r.root, &rq).unwrap();
        assert!(!pv.steps.is_empty());
        assert_eq!(pv.recovery_unavailable_reason, DISCARD_UNAVAILABLE_REASON);
        let mut attempts = 0;
        let error = s
            .worktree_discard(&r, &r.root, &rq, &pv.review, |_, _| attempts += 1)
            .unwrap_err();
        assert_eq!(error.code(), "discard_unavailable");
        assert_eq!(error.to_string(), DISCARD_UNAVAILABLE_REASON);
        assert_eq!(attempts, 0);
        assert!(!lock.exists());
        assert_eq!(raw_index(&dir), idx);
        assert_eq!(fs::read(&tracked).unwrap(), b"edit\n");
        assert_eq!(fs::read(&new).unwrap(), b"new\n");
    }
}

fn assert_unsupported(dir: &Path, scope: DiscardScope, bytes: &[(&str, &[u8])]) {
    let (s, r) = open(dir);
    let idx = raw_index(dir);
    let error = s
        .worktree_discard_preview(&r, &r.root, &req(scope, true))
        .unwrap_err();
    assert_eq!(error.code(), "invalid_path");
    assert_eq!(raw_index(dir), idx);
    for (name, expected) in bytes {
        assert_eq!(fs::read(dir.join(name)).unwrap(), *expected, "{name}");
    }
}

#[test]
fn staged_rename_and_its_source_are_not_discard_targets() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    git(&dir, &["mv", "tracked.txt", "renamed"]);
    // The source is potentially destructive too, even if it reappears as untracked.
    fs::write(dir.join("tracked.txt"), b"new at source\n").unwrap();
    assert!(git(&dir, &["status", "--porcelain=v2"]).starts_with(b"2 R."));
    for name in ["renamed", "tracked.txt"] {
        assert_unsupported(
            &dir,
            DiscardScope::File(p(name)),
            &[("renamed", b"base\n"), ("tracked.txt", b"new at source\n")],
        );
    }
}

#[test]
fn unmerged_file_is_not_a_discard_target() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    git(&dir, &["switch", "-c", "side"]);
    fs::write(dir.join("tracked.txt"), b"side\n").unwrap();
    git(&dir, &["commit", "-am", "side"]);
    git(&dir, &["switch", "main"]);
    fs::write(dir.join("tracked.txt"), b"main\n").unwrap();
    git(&dir, &["commit", "-am", "main"]);
    let merge = git_output(&dir, &["merge", "side"]);
    assert_eq!(merge.status.code(), Some(1));
    assert!(git(&dir, &["status", "--porcelain=v2"]).starts_with(b"u UU"));
    let bytes = fs::read(dir.join("tracked.txt")).unwrap();
    assert_unsupported(
        &dir,
        DiscardScope::File(p("tracked.txt")),
        &[("tracked.txt", &bytes)],
    );
}

#[test]
fn modified_submodule_is_not_a_discard_target() {
    let source = TempDir::new();
    let source = source.committed_repo();
    let t = TempDir::new();
    let dir = t.committed_repo();
    // Local disposable repositories only; no transport outside this fixture.
    git(
        &dir,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--",
            source.to_str().unwrap(),
            "sub",
        ],
    );
    git(&dir, &["commit", "-m", "submodule"]);
    let sub = dir.join("sub");
    fs::write(sub.join("tracked.txt"), b"sub edit\n").unwrap();
    git(&sub, &["add", "tracked.txt"]);
    let sub_index = git(&dir, &["ls-files", "--stage", "--", "sub"]);
    let modules_index = fs::read(dir.join(".git/modules/sub/index")).unwrap();
    let sub_head = git(&sub, &["rev-parse", "HEAD"]);
    assert!(git(&dir, &["status", "--porcelain=v2"]).starts_with(b"1 .M S"));
    assert_unsupported(
        &dir,
        DiscardScope::File(p("sub")),
        &[("sub/tracked.txt", b"sub edit\n")],
    );
    assert_eq!(git(&dir, &["ls-files", "--stage", "--", "sub"]), sub_index);
    assert_eq!(
        fs::read(dir.join(".git/modules/sub/index")).unwrap(),
        modules_index
    );
    assert_eq!(git(&sub, &["rev-parse", "HEAD"]), sub_head);
}

#[cfg(unix)]
#[test]
fn untracked_symlink_is_not_a_discard_target() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    std::os::unix::fs::symlink("tracked.txt", dir.join("link")).unwrap();
    assert_unsupported(
        &dir,
        DiscardScope::File(p("link")),
        &[("tracked.txt", b"base\n")],
    );
    assert_eq!(
        fs::read_link(dir.join("link")).unwrap(),
        Path::new("tracked.txt")
    );
}

#[test]
fn bulk_opt_in_refuses_an_untracked_directory_entry() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    let nested = dir.join("nested");
    git(&dir, &["init", "--template=", "nested"]);
    fs::write(nested.join("inner"), b"untracked in nested repo\n").unwrap();
    fs::write(dir.join("tracked.txt"), b"edit\n").unwrap();
    // A nested repository is surfaced as a directory; ordinary untracked
    // trees are surfaced as individual files and covered by discard.rs.
    assert!(
        git(&dir, &["status", "--porcelain=v2", "--untracked-files=all"]).ends_with(b"? nested/\n")
    );
    assert_unsupported(
        &dir,
        DiscardScope::All,
        &[
            ("nested/inner", b"untracked in nested repo\n"),
            ("tracked.txt", b"edit\n"),
        ],
    );
    assert!(nested.join(".git").is_dir());
}

#[cfg(unix)]
#[test]
fn preview_reports_git_missing_pathspec_file_support_after_open() {
    use common::write_executable;
    use evolgit_git::GitRunner;

    let t = TempDir::new();
    let dir = t.committed_repo();
    fs::write(dir.join("tracked.txt"), b"edit\n").unwrap();
    fs::write(dir.join("staged-new"), b"staged\n").unwrap();
    git(&dir, &["add", "staged-new"]);
    fs::write(dir.join("untracked"), b"new\n").unwrap();
    let before = raw_index(&dir);
    let (current, repo) = open(&dir);
    let hunk_scope = hunk(&current, &repo, DiffSide::Unstaged, "tracked.txt", 0);
    let wrapper = t.path().join("older-git");
    // Open requires 2.36+, but the Git on PATH can change after Open.
    write_executable(
        &wrapper,
        r#"
for arg in "$@"; do
    case "$arg" in
        --version) printf 'git version 2.25.4\n'; exit 0;;
        --pathspec-from-file=*|--pathspec-file-nul) exit 129;;
    esac
done
exec git "$@"
"#,
    );
    let service = RepositoryService::with_runner(GitRunner::new().with_program(wrapper));
    let preview = |file| {
        service.worktree_discard_preview(&repo, &repo.root, &req(DiscardScope::File(p(file)), true))
    };
    for file in ["tracked.txt", "staged-new"] {
        let refusal = preview(file).unwrap_err();
        assert_eq!(refusal.code(), "discard_missing_capability");
        assert_eq!(
            refusal.to_string(),
            "Discard needs Git 2.26 or newer for --pathspec-from-file and --pathspec-file-nul."
        );
    }
    let clean = preview("untracked").unwrap();
    assert_eq!(clean.steps.len(), 1);
    assert_eq!(clean.steps[0].action, DiscardAction::DeleteUntracked);
    assert_eq!(clean.steps[0].paths, [p("untracked")]);

    let patch = service
        .worktree_discard_preview(&repo, &repo.root, &req(hunk_scope, false))
        .unwrap();
    assert_eq!(patch.steps.len(), 1);
    assert_eq!(patch.steps[0].action, DiscardAction::ReverseUnstagedHunk);
    assert_eq!(patch.steps[0].paths, [p("tracked.txt")]);
    assert!(patch.steps[0]
        .patch
        .as_deref()
        .unwrap()
        .ends_with("-base\n+edit\n"));
    assert_eq!(raw_index(&dir), before);
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"edit\n");
    assert_eq!(fs::read(dir.join("staged-new")).unwrap(), b"staged\n");
    assert_eq!(fs::read(dir.join("untracked")).unwrap(), b"new\n");

    // Bulk needs neither restore nor rm with opt-out when
    // there are no tracked edits left. With opt-in it needs rm.
    fs::write(dir.join("tracked.txt"), b"base\n").unwrap();
    let bulk = |opt_in| {
        service.worktree_discard_preview(&repo, &repo.root, &req(DiscardScope::All, opt_in))
    };
    let excluded = bulk(false).unwrap();
    assert!(excluded.steps.is_empty());
    assert_eq!(
        excluded.excluded_new_files,
        [p("staged-new"), p("untracked")]
    );
    assert_eq!(bulk(true).unwrap_err().code(), "discard_missing_capability");
    assert_eq!(raw_index(&dir), before);

    git(&dir, &["restore", "--staged", "--", "staged-new"]);
    let before = raw_index(&dir);
    let untracked_only = bulk(true).unwrap();
    assert_eq!(untracked_only.steps.len(), 1);
    assert_eq!(
        untracked_only.steps[0].action,
        DiscardAction::DeleteUntracked
    );
    assert_eq!(
        untracked_only.steps[0].paths,
        [p("staged-new"), p("untracked")]
    );
    assert!(untracked_only.excluded_new_files.is_empty());
    assert_eq!(raw_index(&dir), before);
    assert_eq!(fs::read(dir.join("tracked.txt")).unwrap(), b"base\n");
    assert_eq!(fs::read(dir.join("staged-new")).unwrap(), b"staged\n");
    assert_eq!(fs::read(dir.join("untracked")).unwrap(), b"new\n");
}

#[test]
fn bulk_discard_keeps_large_literal_path_sets_off_a_single_command_line() {
    let t = TempDir::new();
    let dir = t.committed_repo();
    let names = |prefix| {
        (0..400)
            .map(|i| format!("-{prefix} {i:03} [a]{}", "x".repeat(80)))
            .collect::<Vec<_>>()
    };
    let tracked = names("restore");
    let staged = names("remove");
    let untracked = names("clean");
    let argv_cost = |names: &[String]| {
        names
            .iter()
            .map(|name| name.encode_utf16().count() + 3)
            .sum::<usize>()
    };
    for paths in [&tracked, &staged, &untracked] {
        assert!(argv_cost(paths) > 32_767);
    }
    fs::write(dir.join(".gitignore"), b"ignored\n").unwrap();
    for name in &tracked {
        fs::write(dir.join(name), b"base\n").unwrap();
    }
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-m", "large restore set"]);
    let original = ls(&dir);
    for name in &tracked {
        fs::write(dir.join(name), b"edit\n").unwrap();
    }
    for name in &staged {
        fs::write(dir.join(name), b"staged\n").unwrap();
    }
    git(&dir, &["add", "-A"]);
    for name in &untracked {
        fs::write(dir.join(name), b"untracked\n").unwrap();
    }
    fs::write(dir.join("ignored"), b"keep\n").unwrap();
    let (s, r) = open(&dir);
    let rq = req(DiscardScope::All, true);
    let pv = s.worktree_discard_preview(&r, &r.root, &rq).unwrap();
    for action in [DiscardAction::RestoreHead, DiscardAction::DeleteStagedNew] {
        assert!(
            action.args().contains(&"--pathspec-from-file=-"),
            "{action:?}"
        );
        assert!(action.args().contains(&"--pathspec-file-nul"), "{action:?}");
        assert_eq!(action.args().last(), Some(&"--"));
    }
    let clean = pv
        .steps
        .iter()
        .filter(|step| step.action == DiscardAction::DeleteUntracked)
        .collect::<Vec<_>>();
    assert!(clean.len() > 1);
    for step in clean {
        assert!(
            argv_cost(
                &step
                    .paths
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
            ) < 32_767
        );
    }
    let result = s
        .worktree_discard(&r, &r.root, &rq, &pv.review, |_, _| {
            panic!("the index is not locked")
        })
        .unwrap();
    assert_eq!(result.failure, None);
    assert_eq!(
        result.effects.len(),
        tracked.len() + staged.len() + untracked.len()
    );
    assert!(result
        .effects
        .iter()
        .all(|effect| effect.worktree_changed == Some(true)));
    for name in tracked {
        assert_eq!(fs::read(dir.join(name)).unwrap(), b"base\n");
    }
    for name in staged.iter().chain(&untracked) {
        assert!(!dir.join(name).exists(), "{name}");
    }
    assert_eq!(fs::read(dir.join("ignored")).unwrap(), b"keep\n");
    assert_eq!(ls(&dir), original);
}

//! Opt-in smoke test for real repositories; never part of the default run.
//!
//! Set `EVOLGIT_SMOKE_REPO` to a repository path and run:
//!
//! ```text
//! EVOLGIT_SMOKE_REPO=~/src/repo cargo test -p evolgit-core --test smoke_real_repository -- --ignored --nocapture
//! $env:EVOLGIT_SMOKE_REPO='C:\src\repo'; cargo test -p evolgit-core --test smoke_real_repository -- --ignored --nocapture
//! ```
//!
//! The test uses only `RepositoryService`, prints a compact report with a
//! timing line per call, and proves it is read-only: a snapshot taken with the
//! real `git` binary (HEAD, refs, worktree list, each worktree's status, and
//! the size and mtime of each index) before and after the service calls must be
//! identical. A concurrent external change during the run (for example an
//! editor saving files) can legitimately differ; rerun the test in that case.

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsString,
    fmt::Write as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Instant, UNIX_EPOCH},
};

use evolgit_core::{Repository, RepositoryService, WorktreeEntry, WorktreeStatus};
use evolgit_git::{
    path::GitPath,
    status::{
        AheadBehind, BranchHead, BranchInfo, ChangeKind, Conflict, ConflictKind, FileChange,
        StatusGroups,
    },
    worktree::{Worktree, WorktreeKind},
};

const MAX_LISTED: usize = 5;

fn short_oid(oid: &str) -> &str {
    oid.get(..7).unwrap_or(oid)
}

fn change_letter(kind: ChangeKind) -> char {
    match kind {
        ChangeKind::Unmodified => '.',
        ChangeKind::Modified => 'M',
        ChangeKind::TypeChanged => 'T',
        ChangeKind::Added => 'A',
        ChangeKind::Deleted => 'D',
        ChangeKind::Renamed => 'R',
        ChangeKind::Copied => 'C',
        ChangeKind::UpdatedUnmerged => 'U',
    }
}

fn format_change(change: &FileChange) -> String {
    let letter = change_letter(change.kind);
    match &change.original_path {
        Some(old) => format!("{letter} {old} -> {}", change.path),
        None => format!("{letter} {}", change.path),
    }
}

fn format_group(out: &mut String, name: &str, lines: Vec<String>) {
    if lines.is_empty() {
        return;
    }
    let _ = writeln!(out, "    {name} ({}):", lines.len());
    for line in lines.iter().take(MAX_LISTED) {
        let _ = writeln!(out, "      {line}");
    }
    if lines.len() > MAX_LISTED {
        let _ = writeln!(out, "      ... and {} more", lines.len() - MAX_LISTED);
    }
}

fn format_worktree(entry: &WorktreeEntry) -> String {
    let worktree = &entry.worktree;
    let head = worktree.head.as_deref().map(short_oid).unwrap_or("none");
    let branch = match (&worktree.branch, worktree.detached) {
        (Some(branch), _) => branch
            .strip_prefix("refs/heads/")
            .unwrap_or(branch)
            .to_owned(),
        (None, true) => format!("detached at {head}"),
        (None, false) => "no branch".to_owned(),
    };
    let kind = match worktree.kind {
        WorktreeKind::Main => "main",
        WorktreeKind::Linked => "linked",
        WorktreeKind::Bare => "bare",
    };
    let mut line = format!(
        "  {} {}  [{branch}] kind={kind} exists_on_disk={}",
        if entry.is_selected_root { '*' } else { '-' },
        worktree.path,
        entry.exists_on_disk,
    );
    if let Some(lock) = &worktree.locked {
        let _ = write!(line, " locked({})", lock.reason.as_deref().unwrap_or(""));
    }
    if let Some(prunable) = &worktree.prunable {
        let _ = write!(
            line,
            " prunable({})",
            prunable.reason.as_deref().unwrap_or("")
        );
    }
    line
}

fn format_status(status: &WorktreeStatus) -> String {
    let branch = &status.branch;
    let head = match &branch.head {
        BranchHead::Named(name) => name.clone(),
        BranchHead::Detached => "detached".to_owned(),
        BranchHead::Unknown => "unknown".to_owned(),
    };
    let oid = branch.oid.as_deref().map(short_oid).unwrap_or("none");
    let upstream = match (&branch.upstream, branch.ahead_behind) {
        (Some(name), Some(counts)) => {
            format!("{name} (ahead {}, behind {})", counts.ahead, counts.behind)
        }
        (Some(name), None) => format!("{name} (ahead/behind unavailable)"),
        (None, _) => "none".to_owned(),
    };
    let groups = &status.groups;
    let mut out = format!(
        "  status of {}\n    branch: {head} @ {oid}, upstream: {upstream}\n    counts: staged={} unstaged={} untracked={} conflicted={}\n",
        status.entry.worktree.path,
        groups.staged.len(),
        groups.unstaged.len(),
        groups.untracked.len(),
        groups.conflicted.len(),
    );
    format_group(
        &mut out,
        "staged",
        groups.staged.iter().map(format_change).collect(),
    );
    format_group(
        &mut out,
        "unstaged",
        groups.unstaged.iter().map(format_change).collect(),
    );
    format_group(
        &mut out,
        "untracked",
        groups.untracked.iter().map(GitPath::to_string).collect(),
    );
    format_group(
        &mut out,
        "conflicted",
        groups
            .conflicted
            .iter()
            .map(|conflict| format!("{:?} {}", conflict.kind, conflict.path))
            .collect(),
    );
    out
}

fn format_repository(repo: &Repository) -> String {
    let git = &repo.git;
    format!(
        "git: {} (worktree list -z: {}, --path-format=absolute: {})\nroot: {}\ncommon dir: {}\nkind: {:?}, is_linked_worktree: {}\nlocation: {:?}, warnings: {:?}",
        git.version.raw,
        git.supports_worktree_list_z,
        git.supports_path_format_absolute,
        repo.root,
        repo.common_dir,
        repo.kind,
        repo.is_linked_worktree,
        repo.location,
        repo.warnings,
    )
}

fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|error| panic!("cannot run git: {error}"));
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "exit {:?}: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).trim_end()
        ))
    }
}

fn recorded(result: &Result<Vec<u8>, String>) -> String {
    match result {
        Ok(bytes) => String::from_utf8_lossy(bytes).replace('\0', "\\0"),
        Err(error) => format!("<{error}>"),
    }
}

fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        PathBuf::from(OsStr::from_bytes(bytes))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

fn without_line_ending(bytes: &[u8]) -> &[u8] {
    let line = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    if cfg!(windows) {
        return line.strip_suffix(b"\r").unwrap_or(line);
    }
    line
}

fn index_stamp(index: &Path) -> String {
    match std::fs::metadata(index) {
        Ok(metadata) => {
            let mtime = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|age| format!("{}.{:09}", age.as_secs(), age.subsec_nanos()))
                .unwrap_or_else(|| "unknown".into());
            format!("{} bytes, mtime {mtime}", metadata.len())
        }
        Err(_) => "absent".into(),
    }
}

/// Non-bare worktree directories named by `git worktree list --porcelain -z`.
fn listed_worktree_dirs(list: &[u8]) -> Vec<PathBuf> {
    let mut dirs: Vec<(PathBuf, bool)> = Vec::new();
    for field in list.split(|&byte| byte == 0) {
        if let Some(path) = field.strip_prefix(b"worktree ") {
            dirs.push((path_from_bytes(path), false));
        } else if field == b"bare" {
            if let Some(last) = dirs.last_mut() {
                last.1 = true;
            }
        }
    }
    dirs.into_iter()
        .filter(|(path, bare)| !bare && path.is_dir())
        .map(|(path, _)| path)
        .collect()
}

/// Repository state as seen by the real `git` binary, without optional locks.
fn snapshot(repo: &Path) -> BTreeMap<String, String> {
    let common = git_bytes(
        repo,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .unwrap_or_else(|error| panic!("{} is not readable by git: {error}", repo.display()));
    let common = path_from_bytes(without_line_ending(&common));
    let list = git_bytes(repo, &["worktree", "list", "--porcelain", "-z"]);

    let mut state = BTreeMap::new();
    state.insert(
        "HEAD".into(),
        recorded(&git_bytes(repo, &["rev-parse", "HEAD"])),
    );
    state.insert("refs".into(), recorded(&git_bytes(repo, &["for-each-ref"])));
    state.insert("worktree list".into(), recorded(&list));
    let common_index = common.join("index");
    state.insert(
        format!("index {}", common_index.display()),
        index_stamp(&common_index),
    );
    for dir in listed_worktree_dirs(list.as_deref().unwrap_or_default()) {
        let status = git_bytes(&dir, &["status", "--porcelain=v2", "-z", "--branch"]);
        state.insert(format!("status {}", dir.display()), recorded(&status));
        let index = git_bytes(
            &dir,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        )
        .map(|bytes| path_from_bytes(without_line_ending(&bytes)));
        if let Ok(index) = index {
            state.insert(format!("index {}", index.display()), index_stamp(&index));
        }
    }
    state
}

fn snapshot_diff(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> String {
    let keys: BTreeSet<_> = before.keys().chain(after.keys()).collect();
    let mut diff = String::new();
    for key in keys {
        let (old, new) = (before.get(key), after.get(key));
        if old != new {
            let _ = writeln!(diff, "{key}\n  before: {old:?}\n  after:  {new:?}");
        }
    }
    diff
}

fn timed<T>(label: &str, call: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = call();
    println!("[{:>6} ms] {label}", start.elapsed().as_millis());
    value
}

fn smoke_repo_from_env() -> String {
    let value: Option<OsString> = env::var_os("EVOLGIT_SMOKE_REPO");
    match value.as_deref().and_then(|value| value.to_str()) {
        Some(path) if !path.trim().is_empty() => path.trim().to_owned(),
        _ => panic!(
            "EVOLGIT_SMOKE_REPO is not set to a UTF-8 repository path.\n\
             PowerShell: $env:EVOLGIT_SMOKE_REPO='C:\\src\\repo'\n\
             bash:       export EVOLGIT_SMOKE_REPO=~/src/repo"
        ),
    }
}

#[test]
#[ignore = "opt-in: set EVOLGIT_SMOKE_REPO to a real repository and run with --ignored --nocapture"]
fn inspect_repository_from_env() {
    let raw = smoke_repo_from_env();
    let before = snapshot(Path::new(&raw));

    let service = RepositoryService::new();
    let repo = timed("open_repository", || service.open_repository(&raw))
        .unwrap_or_else(|error| panic!("open_repository failed: {} ({error:?})", error.code()));
    println!("{}", format_repository(&repo));

    let entries = timed("list_worktrees", || service.list_worktrees(&repo))
        .unwrap_or_else(|error| panic!("list_worktrees failed: {} ({error:?})", error.code()));
    println!("worktrees ({}):", entries.len());
    for entry in &entries {
        println!("{}", format_worktree(entry));
    }
    let mut failures = Vec::new();
    for entry in &entries {
        let skip = match (entry.worktree.kind, entry.exists_on_disk) {
            (WorktreeKind::Bare, _) => Some("bare"),
            (_, false) => Some("missing on disk"),
            _ => None,
        };
        if let Some(why) = skip {
            println!("  skipped {} ({why})", entry.worktree.path);
            continue;
        }
        let label = format!("worktree_status {}", entry.worktree.path);
        match timed(&label, || {
            service.worktree_status(&repo, &entry.worktree.path)
        }) {
            Ok(status) => print!("{}", format_status(&status)),
            Err(error) => {
                println!("  worktree_status failed: {} ({error:?})", error.code());
                failures.push(label);
            }
        }
    }

    let after = snapshot(Path::new(&raw));
    assert!(
        before == after,
        "READ-ONLY CHECK: FAILED; a concurrent external change can cause this, rerun to confirm\n{}",
        snapshot_diff(&before, &after)
    );
    println!("READ-ONLY CHECK: OK");
    assert!(failures.is_empty(), "failed calls: {failures:?}");
}

#[test]
fn smoke_helper_formats_report_without_git() {
    let change = |kind, path: &str, old: Option<&str>| FileChange {
        kind,
        path: path.into(),
        original_path: old.map(GitPath::from),
    };
    let status = WorktreeStatus {
        branch: BranchInfo {
            oid: Some("0123456789abcdef".into()),
            head: BranchHead::Named("main".into()),
            upstream: Some("origin/main".into()),
            ahead_behind: Some(AheadBehind {
                ahead: 1,
                behind: 2,
            }),
        },
        groups: StatusGroups {
            staged: vec![
                change(ChangeKind::Renamed, "new name.txt", Some("old name.txt")),
                change(ChangeKind::Added, "added.txt", None),
            ],
            unstaged: (0..7)
                .map(|n| change(ChangeKind::Modified, &format!("file{n}.txt"), None))
                .collect(),
            untracked: vec![GitPath::from(vec![b'b', b'a', 0xff, b'd'])],
            conflicted: vec![Conflict {
                kind: ConflictKind::BothModified,
                path: "clash.txt".into(),
            }],
        },
        unknown_headers: Vec::new(),
        entry: WorktreeEntry {
            worktree: Worktree {
                path: "/work/repo".into(),
                head: None,
                branch: None,
                kind: WorktreeKind::Main,
                detached: false,
                locked: None,
                prunable: None,
                unknown_attributes: Vec::new(),
            },
            exists_on_disk: true,
            is_selected_root: true,
        },
    };

    let report = format_status(&status);
    assert!(report.contains("branch: main @ 0123456, upstream: origin/main (ahead 1, behind 2)"));
    assert!(report.contains("counts: staged=2 unstaged=7 untracked=1 conflicted=1"));
    assert!(report.contains("R old name.txt -> new name.txt"));
    assert!(report.contains("ba\u{fffd}d"));
    assert!(report.contains("BothModified clash.txt"));
    assert!(report.contains("file4.txt"));
    assert!(!report.contains("file5.txt"));
    assert!(report.contains("... and 2 more"));
    assert_eq!(report.matches("... and").count(), 1);
}

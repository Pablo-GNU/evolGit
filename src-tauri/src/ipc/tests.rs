#![allow(clippy::unwrap_used)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

use evolgit_core::RepositoryService;
use evolgit_git::GitRunner;

use super::{
    base64,
    dto::{
        AheadBehindDto, BranchDto, BranchHeadDto, ConflictDto, FileChangeDto, GitDto, GroupsDto,
        LocationDto, PathDto, ReasonDto, RepositoryDto, WarningDto, WorktreeDto, WorktreeStatusDto,
    },
    error::IpcError,
    handlers::{close_repository, list_worktrees, open_repository, worktree_status, AppState},
};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("evolgit-t6-{}-{nonce}", process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn committed_repo(&self) -> PathBuf {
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

fn git_output(cwd: &Path, args: &[&str]) -> Output {
    git_command(cwd).args(args).output().unwrap()
}

fn git(cwd: &Path, args: &[&str]) {
    let output = git_output(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn path_string(path: &Path) -> String {
    path.to_str().unwrap().into()
}

fn assert_code<T: std::fmt::Debug>(result: Result<T, IpcError>, expected: &str) {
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
    let first = open_repository(&state, path_string(&main)).unwrap();
    let second = open_repository(&state, path_string(&topic)).unwrap();
    assert_eq!((&*first.id, &*second.id), ("r1", "r2"));
    assert_eq!(first.kind, "normal");
    assert!(!first.is_linked_worktree);
    assert!(second.is_linked_worktree);
    assert_eq!(second.common_dir, first.common_dir);
    assert!(matches!(first.location, LocationDto::Native));
    assert!(first.warnings.is_empty());
    assert!(first.git.version.starts_with("git version "));
    assert!(first.git.supports_path_format_absolute && first.git.supports_worktree_list_z);

    let entries = list_worktrees(&state, second.id.clone()).unwrap();
    assert_eq!(entries.len(), 3);
    let main_entry = entries.iter().find(|entry| entry.kind == "main").unwrap();
    assert_eq!(main_entry.path, first.root);
    assert!(!main_entry.is_selected_root);
    let selected = entries.iter().find(|entry| entry.is_selected_root).unwrap();
    assert_eq!(selected.path, second.root);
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
        worktree_status(&state, second.id.clone(), detached.path.raw.clone()).unwrap();
    assert!(matches!(
        detached_status.branch.head,
        BranchHeadDto::Detached
    ));
    assert!(detached_status.branch.upstream.is_none());
    assert!(
        detached_status.groups.staged.is_empty() && detached_status.groups.conflicted.is_empty()
    );

    let status = worktree_status(&state, second.id.clone(), selected.path.raw.clone()).unwrap();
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
        worktree_status(&state, second.id.clone(), detached.path.raw.clone()),
        "worktree_missing",
    );
    let updated = list_worktrees(&state, second.id.clone()).unwrap();
    let missing = updated
        .iter()
        .find(|entry| entry.path == detached.path)
        .unwrap();
    assert!(!missing.exists_on_disk && missing.prunable.is_some());

    close_repository(&state, first.id.clone()).unwrap();
    assert_code(
        list_worktrees(&state, first.id.clone()),
        "unknown_repository",
    );
    assert_code(close_repository(&state, first.id), "unknown_repository");
    assert!(list_worktrees(&state, second.id).is_ok());
    assert_eq!(
        open_repository(&state, path_string(&main)).unwrap().id,
        "r3"
    );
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
    let bare = open_repository(&state, at_limit).unwrap();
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
    let repo = open_repository(&state, path_string(&main)).unwrap();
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
fn base64_standard_padded_and_strict() {
    for (bytes, encoded) in [
        (b"".as_slice(), ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
    ] {
        assert_eq!(base64::encode(bytes), encoded);
        assert_eq!(base64::decode(encoded).as_deref(), Some(bytes));
    }
    let bytes = (0..=u8::MAX).collect::<Vec<_>>();
    assert_eq!(base64::decode(&base64::encode(&bytes)).unwrap(), bytes);
    for invalid in [
        "Zg", "Zg=", "Zg===", "Zg=A", "Zg==AAAA", "=AAA", "Zm9=", "Zh==", "AAAA\n", "____", "éé",
    ] {
        assert_eq!(base64::decode(invalid), None, "accepted {invalid:?}");
    }
}

#[test]
fn shell_only_allows_read_only_app_commands() {
    let capability: serde_json::Value =
        serde_json::from_str(include_str!("../../capabilities/default.json")).unwrap();
    assert_eq!(capability["windows"], serde_json::json!(["main"]));
    assert_eq!(
        capability["permissions"],
        serde_json::json!([
            "allow-open-repository",
            "allow-list-worktrees",
            "allow-worktree-status",
            "allow-close-repository",
        ])
    );
    assert!(capability.get("remote").is_none());

    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    assert_eq!(config["app"]["withGlobalTauri"], false);
    assert!(config.get("plugins").is_none());
    let csp = config["app"]["security"]["csp"].as_str().unwrap();
    assert!(csp
        .split("; ")
        .any(|directive| directive == "default-src 'self'"));
    for forbidden in ["unsafe-eval", "unsafe-inline", "*"] {
        assert!(!csp.contains(forbidden), "CSP contains {forbidden}");
    }
}

#[test]
fn dto_json_contract() {
    let path = || PathDto {
        display: "/a".into(),
        raw: "L2E=".into(),
    };
    let repository = RepositoryDto {
        id: "r1".into(),
        root: path(),
        common_dir: path(),
        kind: "normal",
        is_linked_worktree: true,
        location: LocationDto::WslUnc {
            distro: "Debian".into(),
        },
        warnings: vec![
            WarningDto::WslUncPath {
                distro: "Debian".into(),
            },
            WarningDto::SlowWindowsMount,
        ],
        git: GitDto {
            version: "git version 2.53.0".into(),
            supports_path_format_absolute: true,
            supports_worktree_list_z: true,
        },
    };
    assert_eq!(
        serde_json::to_string(&repository).unwrap(),
        concat!(
            r#"{"id":"r1","root":{"display":"/a","raw":"L2E="},"commonDir":{"display":"/a","raw":"L2E="},"kind":"normal","isLinkedWorktree":true,"#,
            r#""location":{"kind":"wslUnc","distro":"Debian"},"warnings":[{"code":"wsl_unc_path","distro":"Debian"},{"code":"slow_windows_mount"}],"#,
            r#""git":{"version":"git version 2.53.0","supportsPathFormatAbsolute":true,"supportsWorktreeListZ":true}}"#
        ),
    );
    let worktree = WorktreeDto {
        path: path(),
        head: Some("oid".into()),
        branch: Some("refs/heads/main".into()),
        kind: "linked",
        detached: false,
        locked: Some(ReasonDto {
            reason: Some("keep".into()),
        }),
        prunable: Some(ReasonDto { reason: None }),
        exists_on_disk: true,
        is_selected_root: false,
    };
    let status = WorktreeStatusDto {
        branch: BranchDto {
            oid: Some("oid".into()),
            head: BranchHeadDto::Named {
                name: "main".into(),
            },
            upstream: Some("origin/main".into()),
            ahead_behind: Some(AheadBehindDto {
                ahead: 1,
                behind: 2,
            }),
        },
        groups: GroupsDto {
            staged: vec![FileChangeDto {
                path: path(),
                kind: "renamed",
                original_path: Some(path()),
            }],
            unstaged: vec![FileChangeDto {
                path: path(),
                kind: "modified",
                original_path: None,
            }],
            untracked: vec![path()],
            conflicted: vec![ConflictDto {
                path: path(),
                kind: "bothModified",
            }],
        },
        worktree,
    };
    assert_eq!(
        serde_json::to_string(&status).unwrap(),
        concat!(
            r#"{"branch":{"oid":"oid","head":{"kind":"named","name":"main"},"upstream":"origin/main","aheadBehind":{"ahead":1,"behind":2}},"#,
            r#""groups":{"staged":[{"path":{"display":"/a","raw":"L2E="},"kind":"renamed","originalPath":{"display":"/a","raw":"L2E="}}],"#,
            r#""unstaged":[{"path":{"display":"/a","raw":"L2E="},"kind":"modified"}],"untracked":[{"display":"/a","raw":"L2E="}],"#,
            r#""conflicted":[{"path":{"display":"/a","raw":"L2E="},"kind":"bothModified"}]},"#,
            r#""worktree":{"path":{"display":"/a","raw":"L2E="},"head":"oid","branch":"refs/heads/main","kind":"linked","detached":false,"#,
            r#""locked":{"reason":"keep"},"prunable":{},"existsOnDisk":true,"isSelectedRoot":false}}"#
        ),
    );
    assert_eq!(
        serde_json::to_string(&BranchDto {
            oid: None,
            head: BranchHeadDto::Unknown,
            upstream: None,
            ahead_behind: None
        })
        .unwrap(),
        r#"{"head":{"kind":"unknown"}}"#
    );
    assert_eq!(
        serde_json::to_string(&IpcError::new("invalid_path", "Bad path")).unwrap(),
        r#"{"code":"invalid_path","message":"Bad path"}"#
    );
}

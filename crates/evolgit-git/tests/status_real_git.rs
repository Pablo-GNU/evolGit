use evolgit_git::status::{parse_status, AheadBehind, BranchHead, ConflictKind, GitPath};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = env::temp_dir().join(format!("evolgit-t3-{}-{nonce}-{sequence}", process::id()));
        fs::create_dir(&path).unwrap_or_else(|error| panic!("create {path:?}: {error}"));
        Self(path)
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

fn run(cwd: &Path, args: &[&str]) -> Output {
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
            "user.name=Status Test",
            "-c",
            "user.email=status@example.invalid",
        ])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("LC_ALL", "C")
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("run git {args:?}: {error}"))
}

fn git(cwd: &Path, args: &[&str]) -> Vec<u8> {
    let output = run(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn status(repo: &Path) -> Vec<u8> {
    git(
        repo,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
        ],
    )
}

fn init(repo: &Path) {
    git(repo, &["init", "--template=", "-b", "main"]);
}

fn write(repo: &Path, name: impl AsRef<Path>, content: &str) {
    fs::write(repo.join(name), content).unwrap_or_else(|error| panic!("write test file: {error}"));
}

#[test]
fn branch_headers_from_real_git() {
    let temp = TempDir::new();
    let root = &temp.0;
    git(
        root,
        &["init", "--bare", "--template=", "-b", "main", "remote.git"],
    );
    let repo = root.join("local");
    fs::create_dir(&repo).unwrap();
    init(&repo);
    let bytes = status(&repo);
    assert_eq!(bytes, b"# branch.oid (initial)\0# branch.head main\0");
    let report = parse_status(&bytes).unwrap();
    assert_eq!(report.branch.oid, None);
    assert_eq!(report.branch.head, BranchHead::Named("main".into()));

    git(&repo, &["commit", "--allow-empty", "-m", "base"]);
    git(&repo, &["remote", "add", "origin", "../remote.git"]);
    git(&repo, &["push", "-u", "origin", "main"]);
    let check = |ahead, behind| {
        let bytes = status(&repo);
        assert!(bytes.starts_with(b"# branch.oid "));
        assert!(bytes.ends_with(format!("\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +{ahead} -{behind}\0").as_bytes()));
        let report = parse_status(&bytes).unwrap();
        assert!(report.branch.oid.is_some() && report.entries.is_empty());
        assert_eq!(report.branch.upstream.as_deref(), Some("origin/main"));
        assert_eq!(
            report.branch.ahead_behind,
            Some(AheadBehind { ahead, behind })
        );
    };
    check(0, 0);
    git(&repo, &["commit", "--allow-empty", "-m", "ahead"]);
    check(1, 0);
    git(root, &["clone", "--template=", "remote.git", "peer"]);
    let peer = root.join("peer");
    git(&peer, &["commit", "--allow-empty", "-m", "behind"]);
    git(&peer, &["push"]);
    git(&repo, &["fetch", "origin"]);
    check(1, 1);
    git(&repo, &["switch", "--detach"]);
    let bytes = status(&repo);
    assert!(bytes.ends_with(b"\0# branch.head (detached)\0"));
    assert_eq!(
        parse_status(&bytes).unwrap().branch.head,
        BranchHead::Detached
    );
}

#[test]
fn tracked_and_untracked_entries_from_real_git() {
    let temp = TempDir::new();
    let repo = &temp.0;
    init(repo);
    for name in ["modified", "both", "deleted", "old name"] {
        write(repo, name, name);
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-m", "base"]);
    for name in ["added", "modified", "both", "untracked name"] {
        write(repo, name, "changed\n");
    }
    git(repo, &["add", "added", "both"]);
    write(repo, "both", "changed again\n");
    git(repo, &["rm", "deleted"]);
    git(repo, &["mv", "old name", "new name"]);

    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        write(repo, OsStr::from_bytes(b"line\n\xff"), "unusual\n");
    }

    let bytes = status(repo);
    let lines: Vec<_> = bytes.split(|&byte| byte == 0).collect();
    for (prefix, suffix) in [
        (b"1 A. ".as_slice(), b" added".as_slice()),
        (b"1 .M ", b" modified"),
        (b"1 MM ", b" both"),
        (b"1 D. ", b" deleted"),
    ] {
        assert!(lines
            .iter()
            .any(|line| line.starts_with(prefix) && line.ends_with(suffix)));
    }
    assert!(lines.windows(2).any(|pair| pair[0].starts_with(b"2 R. ")
        && pair[0].ends_with(b" R100 new name")
        && pair[1] == b"old name"));
    assert!(lines.contains(&b"? untracked name".as_slice()));
    let groups = parse_status(&bytes).unwrap().groups();
    assert_eq!(groups.staged.len(), 4);
    assert_eq!(groups.unstaged.len(), 2);
    assert!(groups.untracked.contains(&GitPath::from("untracked name")));
    #[cfg(unix)]
    {
        assert!(lines.contains(&b"? line\n\xff".as_slice()));
        assert!(groups
            .untracked
            .contains(&GitPath::from(b"line\n\xff".to_vec())));
    }
}

#[test]
fn unmerged_entries_from_real_git() {
    let temp = TempDir::new();
    let repo = &temp.0;
    init(repo);
    write(repo, "modified", "base\n");
    git(repo, &["add", "."]);
    git(repo, &["commit", "-m", "base"]);
    git(repo, &["branch", "topic"]);
    for branch in ["main", "topic"] {
        git(repo, &["switch", branch]);
        write(repo, "modified", branch);
        write(repo, "added", branch);
        git(repo, &["add", "."]);
        git(repo, &["commit", "-m", branch]);
    }
    assert_eq!(run(repo, &["merge", "main"]).status.code(), Some(1));
    let bytes = status(repo);
    let lines: Vec<_> = bytes.split(|&byte| byte == 0).collect();
    for (prefix, suffix) in [(b"u AA ", b" added".as_slice()), (b"u UU ", b" modified")] {
        assert!(lines
            .iter()
            .any(|line| line.starts_with(prefix) && line.ends_with(suffix)));
    }
    let groups = parse_status(&bytes).unwrap().groups();
    assert!(groups.staged.is_empty() && groups.unstaged.is_empty());
    assert_eq!(groups.conflicted.len(), 2);
    assert_eq!(groups.conflicted[0].kind, ConflictKind::BothAdded);
    assert_eq!(groups.conflicted[1].kind, ConflictKind::BothModified);
}

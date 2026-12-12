use evolgit_git::worktree::{parse_worktree_list, WorktreeKind};
use std::error::Error;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

struct TempDir(PathBuf);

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

fn git(cwd: &Path, args: &[&str]) -> io::Result<Vec<u8>> {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name
            .to_str()
            .is_some_and(|s| s.to_ascii_uppercase().starts_with("GIT_"))
        {
            command.env_remove(name);
        }
    }
    let output = command
        .arg("-C")
        .arg(cwd)
        .args([
            "-c",
            "user.name=Worktree Test",
            "-c",
            "user.email=worktree@example.invalid",
        ])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("LC_ALL", "C")
        .args(args)
        .output()?;
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

#[test]
fn real_git_porcelain_nul_layout() -> Result<(), Box<dyn Error>> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("evolgit-t2-{}-{nonce}-{sequence}", process::id()));
    fs::create_dir(&path)?;
    let temp = TempDir(path);
    let repo = temp.0.join("main space");
    let bare = temp.0.join("bare.git");
    let list = ["worktree", "list", "--porcelain", "-z"];
    let reason = "line one\nline two";
    git(
        &temp.0,
        &[
            "init",
            "--template=",
            "--object-format=sha1",
            "-b",
            "main",
            "main space",
        ],
    )?;
    git(&temp.0, &["init", "--template=", "--bare", "bare.git"])?;
    // An unborn linked branch exercises inter-record framing without a commit.
    git(
        &repo,
        &[
            "worktree",
            "add",
            "--orphan",
            "-b",
            "topic",
            "--lock",
            "--reason",
            reason,
            "../linked space",
        ],
    )?;

    let bytes = git(&repo, &list)?;
    let lines: Vec<_> = bytes.split(|&byte| byte == 0).collect();
    let head = b"HEAD 0000000000000000000000000000000000000000".as_slice();
    assert!(lines[0].starts_with(b"worktree "));
    assert_eq!(&lines[1..4], &[head, b"branch refs/heads/main", b""]);
    assert!(lines[4].starts_with(b"worktree "));
    assert_eq!(
        &lines[5..],
        &[
            head,
            b"branch refs/heads/topic",
            b"locked line one\nline two",
            b"",
            b""
        ]
    );

    let bare_bytes = git(&bare, &list)?;
    let lines: Vec<_> = bare_bytes.split(|&byte| byte == 0).collect();
    assert!(lines[0].starts_with(b"worktree "));
    assert_eq!(&lines[1..], &[b"bare".as_slice(), b"", b""]);

    let records = parse_worktree_list(&bytes).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].kind, WorktreeKind::Main);
    assert_eq!(records[1].kind, WorktreeKind::Linked);
    assert_eq!(
        records[1].path.to_path_buf().unwrap().file_name(),
        Some(OsStr::new("linked space"))
    );
    assert_eq!(
        records[1].locked.as_ref().unwrap().reason.as_deref(),
        Some(reason)
    );
    let records = parse_worktree_list(&bare_bytes).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].kind, WorktreeKind::Bare);
    assert_eq!(records[0].head, None);
    Ok(())
}

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = env::temp_dir().join(format!("evolgit-t5-{}-{nonce}-{sequence}", process::id()));
        fs::create_dir(&path).unwrap_or_else(|error| panic!("create {path:?}: {error}"));
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn committed_repo(&self) -> PathBuf {
        git(
            self.path(),
            &["init", "--template=", "-b", "main", "main repo"],
        );
        let repo = self.path().join("main repo");
        git(&repo, &["config", "core.autocrlf", "false"]);
        git(&repo, &["config", "status.renames", "true"]);
        fs::write(repo.join("tracked.txt"), "base\n")
            .unwrap_or_else(|error| panic!("write tracked fixture in {repo:?}: {error}"));
        git(&repo, &["add", "tracked.txt"]);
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

pub fn git(cwd: &Path, args: &[&str]) -> Vec<u8> {
    let output = git_output(cwd, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

pub fn git_output(cwd: &Path, args: &[&str]) -> Output {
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
            "user.name=Core Test",
            "-c",
            "user.email=core@example.invalid",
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

/// Writes an executable shell script and returns only once the kernel accepts
/// exec'ing it. A fork in another test thread can hold the write fd open until
/// its own exec, and exec then fails with ETXTBSY. The script exits at once when
/// `EVOLGIT_WARMUP` is set; it is run that way until the exec succeeds, which
/// proves no writer is left, and nothing opens it for writing afterwards.
#[cfg(unix)]
#[allow(dead_code, clippy::unwrap_used)] // Shared by tests that drive a Git wrapper.
pub fn write_executable(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;

    let mut staging = path.as_os_str().to_owned();
    staging.push(".staging");
    let staging = PathBuf::from(staging);
    let script = format!("#!/bin/sh\n[ -z \"$EVOLGIT_WARMUP\" ] || exit 0\n{body}\n");
    fs::write(&staging, script).unwrap();
    fs::set_permissions(&staging, fs::Permissions::from_mode(0o755)).unwrap();
    fs::rename(&staging, path).unwrap();
    for _ in 0..400 {
        let mut command = Command::new(path);
        command.env("EVOLGIT_WARMUP", "1");
        match command.status() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Ok(_) => return,
            Err(error) => panic!("run {path:?}: {error}"),
        }
    }
    panic!("{path:?} is still busy for writing after 10 s");
}

pub fn linked(repo: &Path, branch: &str) -> PathBuf {
    let path = format!("../{branch} repo");
    git(repo, &["worktree", "add", "-b", branch, &path]);
    repo.with_file_name(format!("{branch} repo"))
}

//! Windows-only tests of the Job Object path, run on a Windows machine with
//! Git for Windows (`cargo test -p evolgit-git`). They need its `sh`; without
//! it they print "skipped" and pass. On Linux they only compile for the
//! `x86_64-pc-windows-gnu` target, so they are not evidence until run on Windows.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{run, windows_job::Job, CancelToken, Exit, OutputChunk};
use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Git for Windows' `sh.exe`, found next to the Git on `PATH` (`<root>\usr\bin`
/// or `<root>\bin`, above Git's exec path).
fn git_sh() -> Option<PathBuf> {
    let out = Command::new("git").arg("--exec-path").output().ok()?;
    let exec_path = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    exec_path
        .ancestors()
        .flat_map(|dir| [dir.join("usr/bin/sh.exe"), dir.join("bin/sh.exe")])
        .find(|sh| sh.is_file())
}

/// The `sh -c script` command a hook would be, with `sh`'s own directory on
/// `PATH` so `sleep` and `cat` resolve.
fn sh_command(sh: &Path, script: &str) -> Command {
    let mut path = vec![sh.parent().unwrap().to_path_buf()];
    path.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    let mut command = Command::new(sh);
    command
        .args(["-c", script])
        .env("PATH", env::join_paths(path).unwrap());
    command
}

fn is_alive(pid: u32) -> bool {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .unwrap();
    // A failed query is not "the process is gone".
    assert!(out.status.success(), "tasklist failed: {:?}", out.status);
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

fn wait_gone(pid: u32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while is_alive(pid) {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Ends the listed processes when a test finishes or fails, so none is left.
struct Cleanup(Vec<u32>);

impl Drop for Cleanup {
    fn drop(&mut self) {
        for pid in &self.0 {
            let _ = Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// The Windows process ids a script printed after `marker`.
fn pids_after(output: &str, marker: &str) -> Option<Vec<u32>> {
    let line = output.lines().find(|l| l.starts_with(marker))?;
    let pids: Vec<u32> = line[marker.len()..]
        .split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect();
    (!pids.is_empty()).then_some(pids)
}

#[test]
fn an_empty_job_can_be_queried_and_terminated() {
    let job = Job::new().unwrap();
    assert_eq!(job.active_processes().unwrap(), 0);
    job.terminate().unwrap();
    job.release().unwrap();
}

#[test]
fn cancel_ends_msys_descendants_that_left_the_windows_parent_tree() {
    let Some(sh) = git_sh() else {
        eprintln!("skipped: Git for Windows sh not found");
        return;
    };
    // A hook-like script: two background commands, like `sleep 778 & sleep 779`.
    let script = "sleep 300 & a=$!; sleep 301 & b=$!; \
                  echo \"pids $(cat /proc/$a/winpid) $(cat /proc/$b/winpid)\"; wait";
    let cancel = CancelToken::new();
    let mut seen = String::new();
    let mut cleanup = Cleanup(Vec::new());
    let mut alive_before_cancel = false;
    let (exit, _, incomplete) = run(
        sh_command(&sh, script),
        Vec::new(),
        &cancel,
        1 << 20,
        Path::new("kill"),
        &mut |chunk: OutputChunk| {
            seen.push_str(&String::from_utf8_lossy(&chunk.bytes));
            if let (false, Some(pids)) = (alive_before_cancel, pids_after(&seen, "pids ")) {
                if pids.len() == 2 {
                    alive_before_cancel = pids.iter().all(|&pid| is_alive(pid));
                    cleanup.0 = pids;
                    cancel.cancel();
                }
            }
        },
    )
    .unwrap();
    assert!(
        alive_before_cancel,
        "both background commands must be running before Cancel; output: {seen:?}"
    );
    assert!(matches!(exit, Exit::Cancelled), "Cancel was not complete");
    assert!(!incomplete);
    // The job ended them: the `taskkill` fallback would have said so.
    assert!(!seen.contains("taskkill"), "fallback used: {seen:?}");
    for &pid in &cleanup.0 {
        assert!(wait_gone(pid), "process {pid} survived Cancel");
    }
}

#[test]
fn a_normal_run_completes_and_reports_its_exit() {
    let Some(sh) = git_sh() else {
        eprintln!("skipped: Git for Windows sh not found");
        return;
    };
    let mut seen = String::new();
    let (exit, output, incomplete) = run(
        sh_command(&sh, "echo hello; exit 3"),
        Vec::new(),
        &CancelToken::new(),
        1 << 20,
        Path::new("kill"),
        &mut |chunk: OutputChunk| seen.push_str(&String::from_utf8_lossy(&chunk.bytes)),
    )
    .unwrap();
    assert!(matches!(exit, Exit::Exited(status) if status.code() == Some(3)));
    assert!(!incomplete);
    assert_eq!(seen.trim(), "hello");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn a_normal_run_does_not_kill_a_process_that_outlives_git() {
    let Some(sh) = git_sh() else {
        eprintln!("skipped: Git for Windows sh not found");
        return;
    };
    let script = "sleep 300 >/dev/null 2>&1 & echo \"pids $(cat /proc/$!/winpid)\"";
    let mut seen = String::new();
    let (exit, _, incomplete) = run(
        sh_command(&sh, script),
        Vec::new(),
        &CancelToken::new(),
        1 << 20,
        Path::new("kill"),
        &mut |chunk: OutputChunk| seen.push_str(&String::from_utf8_lossy(&chunk.bytes)),
    )
    .unwrap();
    let pids = pids_after(&seen, "pids ").expect("the script prints the process id");
    let _cleanup = Cleanup(pids.clone());
    assert!(matches!(exit, Exit::Exited(status) if status.success()));
    assert!(!incomplete);
    thread::sleep(Duration::from_millis(500));
    assert!(
        is_alive(pids[0]),
        "the job handle closing at the end of a normal run killed a survivor"
    );
}

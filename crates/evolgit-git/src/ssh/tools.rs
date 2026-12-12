//! The OpenSSH programs this module runs: one bounded, shell-free invocation.
//!
//! Every call is an argument array, has no TTY, drops the variables that would
//! redirect Git to another repository (the crate's rule), runs with `LC_ALL=C`
//! so its messages are the ones the tests recorded, and is killed after the
//! configured time limit. `CREATE_NO_WINDOW` keeps a console from flashing in
//! the desktop app, as the read-only runner does. Output is capped: these tools
//! print a handful of lines.

use super::SshError;
use crate::runner::remove_repository_environment;
use std::{
    env,
    io::{self, Read, Write},
    path::{self, Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// Nothing here prints more than a few lines; a longer answer is cut.
pub(super) const OUTPUT_LIMIT: usize = 64 * 1024;
/// How often the child's exit is looked at while it works.
const POLL: Duration = Duration::from_millis(5);
/// How long a reader may take to deliver what it already has after the exit.
const COLLECT: Duration = Duration::from_millis(500);

pub(super) struct Output {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Finds a program in PATH (or in the selected OpenSSH directory first).
pub(super) fn find_program(name: &str, sibling_dir: Option<&Path>) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    #[cfg(windows)]
    let extensions = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE".into());
    for dir in sibling_dir
        .map(Path::to_path_buf)
        .into_iter()
        .chain(env::split_paths(&path))
    {
        let candidate = path::absolute(dir.join(name)).ok()?;
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            if candidate
                .metadata()
                .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
            {
                return Some(candidate);
            }
        }
        #[cfg(windows)]
        for ext in extensions.split(';') {
            // Batch files require cmd.exe and cannot be invoked as OpenSSH binaries.
            if ext.eq_ignore_ascii_case(".exe") || ext.eq_ignore_ascii_case(".com") {
                let executable = candidate.with_extension(&ext[1..]);
                if executable.is_file() {
                    return Some(executable);
                }
            }
        }
    }
    None
}

/// Runs `program` with `args`, optionally writing `input` to its stdin.
pub(super) fn run(
    program: &Path,
    tool: &'static str,
    args: &[&str],
    input: Option<&[u8]>,
    home: Option<&Path>,
    timeout: Duration,
    cwd: Option<&Path>,
) -> Result<Output, SshError> {
    let mut command = Command::new(program);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    command
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("LC_ALL", "C")
        .env("LANG", "C");
    if let Some(home) = home {
        command.env("HOME", home);
        #[cfg(windows)]
        {
            command.env("USERPROFILE", home);
        }
    }
    remove_repository_environment(&mut command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Unverified on Windows, as in the read-only runner.
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => SshError::ToolMissing {
            tool: tool.to_owned(),
        },
        _ => SshError::ToolFailed {
            tool: tool.to_owned(),
            code: None,
            stderr: error.to_string(),
        },
    })?;

    let missing_pipe = || SshError::ToolFailed {
        tool: tool.to_owned(),
        code: None,
        stderr: "the pipe was not configured".into(),
    };
    let (sender, receiver) = mpsc::channel();
    let stdout = child.stdout.take().ok_or_else(missing_pipe)?;
    let stderr = child.stderr.take().ok_or_else(missing_pipe)?;
    spawn_reader(stdout, false, sender.clone());
    spawn_reader(stderr, true, sender);
    if let Some(input) = input {
        if let Some(mut pipe) = child.stdin.take() {
            // The input is a single short line: it fits in the pipe buffer, so
            // this cannot wait on a child that is still writing its answer.
            let _ = pipe.write_all(input);
        }
    }

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                if tool == "ssh-keyscan" {
                    // A scan can report a failure while other attempts are
                    // pending. Keep that diagnostic even when we stop waiting.
                    break None;
                }
                return Err(SshError::Timeout {
                    tool: tool.to_owned(),
                    after: timeout,
                });
            }
            Ok(None) => thread::sleep(POLL),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.into());
            }
        }
    };

    // After killing a scan, share one deadline across the readers: a
    // descendant can keep either pipe open. Only stderr can affect a timeout.
    let collect_deadline = Instant::now() + COLLECT;
    let mut captured = [Vec::new(), Vec::new()];
    for _ in 0..2 {
        let wait = if status.is_none() {
            collect_deadline.saturating_duration_since(Instant::now())
        } else {
            COLLECT
        };
        match receiver.recv_timeout(wait) {
            Ok((is_stderr, bytes)) => {
                captured[usize::from(is_stderr)] = bytes;
                if status.is_none() && is_stderr {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let stderr = String::from_utf8_lossy(&captured[1]);
    let Some(status) = status else {
        return Err(keyscan_error(&stderr).unwrap_or_else(|| SshError::Timeout {
            tool: tool.to_owned(),
            after: timeout,
        }));
    };
    Ok(Output {
        success: status.success(),
        code: status.code(),
        stdout: String::from_utf8_lossy(&captured[0]).into_owned(),
        stderr: stderr.trim_end().to_owned(),
    })
}

fn spawn_reader(
    mut pipe: impl Read + Send + 'static,
    is_stderr: bool,
    sender: mpsc::Sender<(bool, Vec<u8>)>,
) {
    let _ = thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let mut chunk = [0; 8 * 1024];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => bytes.extend_from_slice(&chunk[..read]),
            }
            if bytes.len() >= OUTPUT_LIMIT {
                bytes.truncate(OUTPUT_LIMIT);
                break;
            }
        }
        let _ = sender.send((is_stderr, bytes));
    });
}

/// `ssh-keyscan` prints the server's identification as a comment on stderr.
pub(super) fn keyscan_diagnostics(stderr: &str) -> impl Iterator<Item = &str> {
    stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// Prefer a reported negotiation failure over a refused connection from
/// another attempt. Neither diagnostic requires forwarding raw server text.
pub(super) fn keyscan_error(stderr: &str) -> Option<SshError> {
    if keyscan_diagnostics(stderr).any(|line| line.contains("choose_kex: unsupported KEX method")) {
        Some(SshError::UnsupportedKeyExchange)
    } else if keyscan_diagnostics(stderr).any(|line| line.ends_with(": Connection refused")) {
        Some(SshError::Unreachable {
            detail: "ssh-keyscan: Connection refused".into(),
        })
    } else {
        None
    }
}

/// Whether `text` is a `type base64` pair safe to compare and to write into a
/// `known_hosts` line: OpenSSH key types and standard base64 only.
pub(super) fn is_key_pair(key_type: &str, blob: &str) -> bool {
    let type_ok = !key_type.is_empty()
        && key_type
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'@' | b'.'));
    let blob_ok = !blob.is_empty()
        && blob
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='));
    type_ok && blob_ok
}

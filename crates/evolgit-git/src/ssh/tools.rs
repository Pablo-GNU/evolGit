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
    io::{self, Read, Write},
    path::Path,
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

/// Runs `program` with `args`, optionally writing `input` to its stdin.
pub(super) fn run(
    program: &Path,
    tool: &'static str,
    args: &[&str],
    input: Option<&[u8]>,
    home: Option<&Path>,
    timeout: Duration,
) -> Result<Output, SshError> {
    let mut command = Command::new(program);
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
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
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

    // Both readers end at EOF; a descendant that keeps a pipe open (a killed
    // stand-in for a hung tool) is not waited for.
    let mut captured = [Vec::new(), Vec::new()];
    for _ in 0..2 {
        match receiver.recv_timeout(COLLECT) {
            Ok((is_stderr, bytes)) => captured[usize::from(is_stderr)] = bytes,
            Err(_) => break,
        }
    }
    Ok(Output {
        success: status.success(),
        code: status.code(),
        stdout: String::from_utf8_lossy(&captured[0]).into_owned(),
        stderr: String::from_utf8_lossy(&captured[1]).trim_end().to_owned(),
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

/// The first non-empty line of a tool's complaint, for a message that is shown.
pub(super) fn first_line(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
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

//! One spawned agent process and the threads that move its bytes, so that the
//! caller can wait on a channel with a timeout instead of on a pipe.

use std::{
    fmt,
    io::{self, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, PoisonError,
    },
    thread,
    time::Duration,
};

use crate::{
    line::{self, Line},
    ring::Ring,
    Launcher,
};

/// Largest response line accepted from the agent. The agent refuses to write a
/// longer one and answers `response_too_large` instead, so a longer line comes
/// from a misbehaving agent and ends the session.
pub use evolgit_wire::input::MAX_RESPONSE_LINE_BYTES as MAX_RESPONSE_BYTES;

/// How long to wait for the stderr reader to see the end of the stream once
/// stdout has closed, so the exit diagnostics are complete.
const STDERR_SETTLE: Duration = Duration::from_millis(300);

/// Why the process can no longer be used.
#[derive(Debug)]
pub enum Fault {
    Timeout(Duration),
    Closed,
    Io(io::Error),
    Oversize,
    Malformed(String),
    /// A line arrived that no request asked for.
    Unsolicited,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout(after) => write!(f, "the agent timed out after {after:?}"),
            Self::Closed => f.write_str("the agent closed the connection"),
            Self::Io(error) => write!(f, "I/O error talking to the agent: {error}"),
            Self::Oversize => write!(
                f,
                "the agent sent a response larger than {MAX_RESPONSE_BYTES} bytes"
            ),
            Self::Malformed(reason) => write!(f, "the agent sent an invalid response: {reason}"),
            Self::Unsolicited => f.write_str("the agent sent unsolicited output"),
        }
    }
}

pub struct Session {
    child: Option<Child>,
    requests: mpsc::Sender<Vec<u8>>,
    responses: mpsc::Receiver<Result<Vec<u8>, Fault>>,
    /// Set by the reader when a line found the one-slot queue full: more output
    /// than requests. The reader stops reading, so the pipe applies backpressure.
    flooded: Arc<AtomicBool>,
    /// Set by the reader when the output ended for good (EOF, I/O error, oversize).
    ended: Arc<AtomicBool>,
    stderr: Arc<Mutex<Ring>>,
    /// Disconnects when the stderr reader finishes; nothing is ever sent.
    stderr_ended: mpsc::Receiver<()>,
}

/// CREATE_NO_WINDOW prevents a console flash in the desktop app. Unverified on Windows.
pub fn no_console_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// `stderr_ring` receives this process's stderr and nothing else.
pub fn spawn(launcher: &Launcher, stderr_ring: Arc<Mutex<Ring>>) -> io::Result<Session> {
    let mut command = Command::new(launcher.program());
    command
        .args(launcher.args())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_console_window(&mut command);
    let mut child = command.spawn()?;
    let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(io::Error::other("the agent's pipes are unavailable"));
    };

    let (requests, request_lines) = mpsc::channel::<Vec<u8>>();
    // A conversation has one line outstanding at a time, so one slot is enough.
    let (response_tx, responses) = mpsc::sync_channel(1);
    let flooded = Arc::new(AtomicBool::new(false));
    let (stderr_done, stderr_ended) = mpsc::channel::<()>();

    // Writing from a thread keeps a full pipe (a hung agent) off the caller.
    let write_errors = response_tx.clone();
    thread::spawn(move || {
        for request in request_lines {
            if let Err(error) = stdin.write_all(&request).and_then(|()| stdin.flush()) {
                let _ = write_errors.try_send(Err(Fault::Io(error)));
                return;
            }
        }
    });

    let reader_flooded = Arc::clone(&flooded);
    let ended = Arc::new(AtomicBool::new(false));
    let reader_ended = Arc::clone(&ended);
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            match line::read_line(&mut reader, MAX_RESPONSE_BYTES) {
                Ok(Line::Text(text)) => match response_tx.try_send(Ok(text)) {
                    Ok(()) => {}
                    // More output than requests. Hold this one line and stop
                    // reading: the pipe fills and the agent blocks, so nothing
                    // grows. The session ends on the next exchange, which drops
                    // the receiver and releases this thread.
                    Err(mpsc::TrySendError::Full(held)) => {
                        reader_flooded.store(true, Ordering::SeqCst);
                        if response_tx.send(held).is_err() {
                            return;
                        }
                    }
                    Err(mpsc::TrySendError::Disconnected(_)) => return,
                },
                // The last item of a session may wait for a slot.
                Ok(Line::Eof) => return finish(&reader_ended, &response_tx, Fault::Closed),
                Ok(Line::Oversize) => return finish(&reader_ended, &response_tx, Fault::Oversize),
                Err(error) => return finish(&reader_ended, &response_tx, Fault::Io(error)),
            }
        }
    });

    let ring = Arc::clone(&stderr_ring);
    thread::spawn(move || {
        let _done = stderr_done;
        let mut chunk = [0u8; 1024];
        loop {
            match stderr.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(read) => ring
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(&chunk[..read]),
            }
        }
    });

    Ok(Session {
        child: Some(child),
        requests,
        responses,
        flooded,
        ended,
        stderr: stderr_ring,
        stderr_ended,
    })
}

fn finish(ended: &AtomicBool, queue: &mpsc::SyncSender<Result<Vec<u8>, Fault>>, fault: Fault) {
    ended.store(true, Ordering::SeqCst);
    let _ = queue.send(Err(fault));
}

impl Session {
    /// False once the process exited or its output ended: the session is spent.
    pub fn is_alive(&mut self) -> bool {
        !self.ended.load(Ordering::SeqCst)
            && self
                .child
                .as_mut()
                .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    /// Sends one line and waits at most `timeout` for the next line back.
    pub fn exchange(&self, line: Vec<u8>, timeout: Duration) -> Result<Vec<u8>, Fault> {
        // Anything already queued, or an overflow, was not asked for.
        match self.responses.try_recv() {
            Ok(Ok(_)) => return Err(Fault::Unsolicited),
            Ok(Err(fault)) => return Err(fault),
            Err(_) => {}
        }
        if self.flooded.load(Ordering::SeqCst) {
            return Err(Fault::Unsolicited);
        }
        self.requests.send(line).map_err(|_| Fault::Closed)?;
        match self.responses.recv_timeout(timeout) {
            Ok(response) => response,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(Fault::Timeout(timeout)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Fault::Closed),
        }
    }

    /// What this process wrote to stderr (the last 8 KiB).
    pub fn stderr_bytes(&self) -> Vec<u8> {
        self.stderr
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .to_vec()
    }

    /// After the process closed its output, gives stderr a moment to reach EOF.
    pub fn settle_stderr(&self) {
        let _ = self.stderr_ended.recv_timeout(STDERR_SETTLE);
    }
}

impl Drop for Session {
    /// Kills the process and reaps it on a detached thread, so neither a
    /// stuck process nor a slow `wait` can hold up the caller.
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

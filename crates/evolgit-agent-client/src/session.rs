//! One spawned agent process and the threads that move its bytes, so that the
//! caller can wait on a channel with a timeout instead of on a pipe.

use std::{
    collections::HashMap,
    fmt,
    io::{self, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, MutexGuard, PoisonError,
    },
    thread,
    time::Duration,
};

use evolgit_wire::{
    clone::CLONE_EVENT_METHOD, commit::COMMIT_EVENT_METHOD, discard::DISCARD_EVENT_METHOD,
    stage::STAGE_EVENT_METHOD,
};
use serde::Deserialize;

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

impl Fault {
    /// The same fault again, for each commit that was waiting when the session ended.
    fn copy(&self) -> Self {
        match self {
            Self::Timeout(after) => Self::Timeout(*after),
            Self::Closed => Self::Closed,
            Self::Io(error) => Self::Io(io::Error::new(error.kind(), error.to_string())),
            Self::Oversize => Self::Oversize,
            Self::Malformed(reason) => Self::Malformed(reason.clone()),
            Self::Unsolicited => Self::Unsolicited,
        }
    }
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

/// What a running operation (a commit, a clone) is told, in the order the agent wrote it.
pub enum Streamed {
    /// One event notification line; whether it counts in the backlog
    /// (an output event), decided once, where it was read.
    Event(Vec<u8>, bool),
    /// The response to the request, or why there will be none.
    Final(Result<Vec<u8>, Fault>),
}

/// Output events queued for an operation that its caller has not taken yet. Past it
/// the reader drops further output (and counts it) instead of waiting, so the
/// replies behind it, a cancellation's among them, stay readable.
const EVENT_QUEUE: usize = 256;

/// A notification is a small line; a longer one is not routed.
const MAX_NOTIFICATION_BYTES: usize = 1024 * 1024;

/// How the agent's serializer starts every notification line.
const NOTIFICATION_PREFIX: &[u8] = br#"{"jsonrpc":"2.0","method":"#;

struct Operation {
    request_id: u64,
    tx: mpsc::Sender<Streamed>,
    backlog: Backlog,
}

/// Output events sent and not yet taken, and output events dropped.
pub type Backlog = Arc<(AtomicUsize, AtomicUsize)>;

/// The background operations in flight, by the notification method they stream
/// and the operation id their caller chose: a commit and a clone may both be
/// `op1` and never learn each other's events.
type Operations = Arc<Mutex<HashMap<String, Operation>>>;

/// The key of one operation: its notification method and its id. One string, so
/// that a lookup allocates once and the method can never be confused with the id.
fn operation_key(notification: &str, operation_id: &str) -> String {
    format!("{notification}\u{0}{operation_id}")
}

/// The notification method of each background operation the client routes.
fn notification_method(method: &str) -> Option<&'static str> {
    [
        COMMIT_EVENT_METHOD,
        CLONE_EVENT_METHOD,
        STAGE_EVENT_METHOD,
        DISCARD_EVENT_METHOD,
    ]
    .into_iter()
    .find(|known| *known == method)
}

fn operations_of(operations: &Operations) -> MutexGuard<'_, HashMap<String, Operation>> {
    operations.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Forgets the operation when dropped, whatever way the wait ended.
pub struct Registration {
    operations: Operations,
    key: String,
    pub operation_id: String,
    request_id: u64,
    pub backlog: Backlog,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut operations = operations_of(&self.operations);
        if operations
            .get(&self.key)
            .is_some_and(|known| known.request_id == self.request_id)
        {
            operations.remove(&self.key);
        }
    }
}

#[derive(Deserialize)]
struct Envelope {
    method: String,
    params: NotificationParams,
    id: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotificationParams {
    operation_id: String,
    event: Option<String>,
}

#[derive(Deserialize)]
struct ResponseId {
    id: Option<u64>,
}

/// Gives a line that belongs to an operation in flight (a commit, a clone) to
/// that operation. Anything else (and every line while none is in flight) is an
/// ordinary response, which keeps the one-slot rules: output nobody asked for is
/// still a violation.
fn route(operations: &Operations, line: &[u8]) -> bool {
    let target = {
        let mut map = operations_of(operations);
        if map.is_empty() {
            return false;
        }
        if line.starts_with(NOTIFICATION_PREFIX) {
            let Some(envelope) = Some(line)
                .filter(|line| line.len() <= MAX_NOTIFICATION_BYTES)
                .and_then(|line| serde_json::from_slice::<Envelope>(line).ok())
                .filter(|envelope| envelope.id.is_none())
            else {
                return false;
            };
            let Some(method) = notification_method(&envelope.method) else {
                return false;
            };
            let key = operation_key(method, &envelope.params.operation_id);
            let operation = map.get(&key);
            // Lock attempts, phases and the cap notice are never dropped.
            let output = envelope.params.event.as_deref() == Some("output");
            if let Some(operation) = operation.filter(|_| output) {
                let (queued, dropped) = &*operation.backlog;
                if queued.load(Ordering::SeqCst) >= EVENT_QUEUE {
                    dropped.fetch_add(1, Ordering::SeqCst);
                    return true;
                }
                queued.fetch_add(1, Ordering::SeqCst);
            }
            operation
                .map(|operation| (operation.tx.clone(), Streamed::Event(line.to_vec(), output)))
        } else {
            let Some(id) = serde_json::from_slice::<ResponseId>(line)
                .ok()
                .and_then(|response| response.id)
            else {
                return false;
            };
            let key = map
                .iter()
                .find(|(_, operation)| operation.request_id == id)
                .map(|(key, _)| key.clone());
            key.and_then(|key| map.remove(&key))
                .map(|operation| (operation.tx, Streamed::Final(Ok(line.to_vec()))))
        }
    };
    match target {
        // A caller that left drops the message.
        Some((tx, message)) => {
            let _ = tx.send(message);
            true
        }
        None => false,
    }
}

/// Operations are waiting and `line` is not the response to request `awaiting`.
fn answers_nothing(operations: &Operations, awaiting: u64, line: &[u8]) -> bool {
    let id = serde_json::from_slice::<ResponseId>(line).ok();
    !operations_of(operations).is_empty() && id.and_then(|response| response.id) != Some(awaiting)
}

/// The session ended: every operation still waiting learns why.
fn end_operations(operations: &Operations, fault: &Fault) {
    for (_, operation) in operations_of(operations).drain() {
        let _ = operation.tx.send(Streamed::Final(Err(fault.copy())));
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
    operations: Operations,
    /// The id of the ordinary request in flight, 0 when none.
    awaiting: Arc<AtomicU64>,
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

    let operations: Operations = Arc::default();

    // Writing from a thread keeps a full pipe (a hung agent) off the caller.
    let write_errors = response_tx.clone();
    let write_operations = Arc::clone(&operations);
    thread::spawn(move || {
        for request in request_lines {
            if let Err(error) = stdin.write_all(&request).and_then(|()| stdin.flush()) {
                let fault = Fault::Io(error);
                end_operations(&write_operations, &fault);
                let _ = write_errors.try_send(Err(fault));
                return;
            }
        }
    });

    let reader_flooded = Arc::clone(&flooded);
    let ended = Arc::new(AtomicBool::new(false));
    let reader_ended = Arc::clone(&ended);
    let reader_operations = Arc::clone(&operations);
    let awaiting = Arc::new(AtomicU64::new(0));
    let reader_awaiting = Arc::clone(&awaiting);
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let operations = reader_operations;
        loop {
            match line::read_line(&mut reader, MAX_RESPONSE_BYTES) {
                Ok(Line::Text(text)) if route(&operations, &text) => {}
                Ok(Line::Text(text)) => {
                    // While commits wait, a line that no commit claims is legitimate only
                    // as the answer to the one ordinary request in flight. Anything
                    // else (a notification nobody asked for, a reply with another id,
                    // an error with no id) will never reach the commits through the
                    // one-slot reply, so it ends their wait here.
                    if answers_nothing(&operations, reader_awaiting.load(Ordering::SeqCst), &text) {
                        let reason = "a message matches no request in flight".into();
                        end_operations(&operations, &Fault::Malformed(reason));
                    }
                    match response_tx.try_send(Ok(text)) {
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
                    }
                }
                // The last item of a session may wait for a slot.
                Ok(Line::Eof) => {
                    return finish(&reader_ended, &operations, &response_tx, Fault::Closed)
                }
                Ok(Line::Oversize) => {
                    return finish(&reader_ended, &operations, &response_tx, Fault::Oversize)
                }
                Err(error) => {
                    return finish(&reader_ended, &operations, &response_tx, Fault::Io(error))
                }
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
        operations,
        awaiting,
    })
}

fn finish(
    ended: &AtomicBool,
    operations: &Operations,
    queue: &mpsc::SyncSender<Result<Vec<u8>, Fault>>,
    fault: Fault,
) {
    // Before the commits are told, so that one that registers meanwhile sees it.
    ended.store(true, Ordering::SeqCst);
    end_operations(operations, &fault);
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

    /// Anything already queued, or an overflow, was not asked for.
    fn check_nothing_unasked(&self) -> Result<(), Fault> {
        match self.responses.try_recv() {
            Ok(Ok(_)) => return Err(Fault::Unsolicited),
            Ok(Err(fault)) => return Err(fault),
            Err(_) => {}
        }
        if self.flooded.load(Ordering::SeqCst) {
            return Err(Fault::Unsolicited);
        }
        Ok(())
    }

    /// Sends the request line of a background operation (a commit, a clone) and
    /// registers it, so that its notifications and its response go to the returned
    /// queue instead of the one-slot reply. `notification` is the method the agent
    /// streams it with. `None`: an operation with this id and method is in flight.
    pub fn start_operation(
        &self,
        notification: &'static str,
        operation_id: &str,
        request_id: u64,
        line: Vec<u8>,
    ) -> Result<Option<(mpsc::Receiver<Streamed>, Registration)>, Fault> {
        self.check_nothing_unasked()?;
        let (tx, events) = mpsc::channel();
        let backlog = Backlog::default();
        let key = operation_key(notification, operation_id);
        {
            let mut operations = operations_of(&self.operations);
            if operations.contains_key(&key) {
                return Ok(None);
            }
            let backlog = Arc::clone(&backlog);
            let operation = Operation {
                request_id,
                tx,
                backlog,
            };
            operations.insert(key.clone(), operation);
        }
        let registration = Registration {
            operations: Arc::clone(&self.operations),
            key,
            operation_id: operation_id.to_owned(),
            request_id,
            backlog,
        };
        // The reader marks the end before it tells the operations: past this point a
        // session that ended either told this one or is seen here.
        if self.ended.load(Ordering::SeqCst) {
            return Err(Fault::Closed);
        }
        self.requests.send(line).map_err(|_| Fault::Closed)?;
        Ok(Some((events, registration)))
    }

    /// Sends one line and waits at most `timeout` for the next line back.
    pub fn exchange(&self, id: u64, line: Vec<u8>, timeout: Duration) -> Result<Vec<u8>, Fault> {
        self.check_nothing_unasked()?;
        self.awaiting.store(id, Ordering::SeqCst);
        self.requests.send(line).map_err(|_| Fault::Closed)?;
        let response = match self.responses.recv_timeout(timeout) {
            Ok(response) => response,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(Fault::Timeout(timeout)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Fault::Closed),
        };
        self.awaiting.store(0, Ordering::SeqCst);
        response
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

use super::{GitError, GitOutput};
use std::{
    io::{self, Read, Write},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc, Mutex, MutexGuard, PoisonError,
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) fn run(
    command: &mut Command,
    timeout: Duration,
    limit: usize,
) -> Result<(ExitStatus, GitOutput), GitError> {
    run_with_input(command, timeout, limit, None)
}

pub(super) fn run_with_input(
    command: &mut Command,
    timeout: Duration,
    limit: usize,
    input: Option<Vec<u8>>,
) -> Result<(ExitStatus, GitOutput), GitError> {
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    sweep(&mut pending(), exited);
    let start = Instant::now();
    let mut child = command.spawn().map_err(|error| {
        let program = || command.get_program().into();
        match error.kind() {
            io::ErrorKind::NotFound => GitError::GitNotFound { program: program() },
            io::ErrorKind::PermissionDenied => GitError::NotExecutable { program: program() },
            _ => error.into(),
        }
    })?;
    let result = collect(&mut child, start, timeout, limit, input);
    if result.is_err() {
        // Known gaps: Git's helpers survive this kill; descendants keep pipes open.
        let _ = child.kill();
        reap(child);
    }
    result
}

static PENDING: Mutex<Vec<Child>> = Mutex::new(Vec::new());
static REAPER: Mutex<bool> = Mutex::new(false);

fn exited(child: &mut Child) -> bool {
    !matches!(child.try_wait(), Ok(None))
}

/// Removes the children for which the non-blocking `exited` poll says so.
pub(super) fn sweep<T>(pending: &mut Vec<T>, exited: impl Fn(&mut T) -> bool) {
    pending.retain_mut(|child| !exited(child));
}

fn pending() -> MutexGuard<'static, Vec<Child>> {
    PENDING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Queues a killed child for the reaper thread, which polls each pending child
/// every 50 ms; without the thread, the next `run` sweeps the queue.
fn reap(child: Child) {
    pending().push(child);
    ensure_reaper(&REAPER, || {
        thread::Builder::new()
            .spawn(|| loop {
                sweep(&mut pending(), exited);
                thread::sleep(Duration::from_millis(50));
            })
            .map(drop)
    });
}

pub(super) fn ensure_reaper(running: &Mutex<bool>, spawn: impl FnOnce() -> io::Result<()>) {
    let mut running = running.lock().unwrap_or_else(PoisonError::into_inner);
    if !*running {
        *running = spawn().is_ok();
    }
}

enum Stream {
    Stdout,
    Stderr,
}

type Captured = (Stream, Result<Vec<u8>, GitError>);

fn collect(
    child: &mut Child,
    start: Instant,
    timeout: Duration,
    limit: usize,
    input: Option<Vec<u8>>,
) -> Result<(ExitStatus, GitOutput), GitError> {
    let missing_pipe = || io::Error::other("Git output pipe was not configured");
    let stdout = child.stdout.take().ok_or_else(missing_pipe)?;
    let stderr = child.stderr.take().ok_or_else(missing_pipe)?;
    let (sender, receiver) = mpsc::channel();

    let total = Arc::new(AtomicUsize::new(0));
    // Don't join on cancellation: a descendant may still hold a pipe open after
    // we kill and reap Git. Readers exit on EOF, error, or when they hit the cap.
    capture(
        stdout,
        Stream::Stdout,
        sender.clone(),
        Arc::clone(&total),
        limit,
    )?;
    capture(stderr, Stream::Stderr, sender, total, limit)?;
    if let Some(input) = input {
        let mut stdin = child.stdin.take().ok_or_else(missing_pipe)?;
        // Run alongside the output readers: an early refusal can fill stderr
        // without consuming the entire patch. Git's exit reports that refusal.
        thread::Builder::new().spawn(move || drop(stdin.write_all(&input)))?;
    }

    let timeout_error = || GitError::Timeout { after: timeout };
    let remaining = || {
        let left = timeout.saturating_sub(start.elapsed());
        if left.is_zero() {
            Err(timeout_error())
        } else {
            Ok(left)
        }
    };
    let mut output = GitOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    for _ in 0..2 {
        let (stream, bytes) = receiver
            .recv_timeout(remaining()?)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => timeout_error(),
                mpsc::RecvTimeoutError::Disconnected => {
                    io::Error::other("Git output reader stopped").into()
                }
            })?;
        match stream {
            Stream::Stdout => output.stdout = bytes?,
            Stream::Stderr => output.stderr = bytes?,
        }
    }

    // EOF can come before process exit; wait only up to the same deadline.
    loop {
        let left = remaining()?;
        if let Some(status) = child.try_wait()? {
            return Ok((status, output));
        }
        thread::sleep(left.min(Duration::from_millis(5)));
    }
}

fn capture(
    mut pipe: impl Read + Send + 'static,
    stream: Stream,
    sender: mpsc::Sender<Captured>,
    total: Arc<AtomicUsize>,
    limit: usize,
) -> io::Result<()> {
    thread::Builder::new().spawn(move || {
        let result = read_capped(&mut pipe, &total, limit);
        let _ = sender.send((stream, result));
    })?;
    Ok(())
}

fn read_capped(
    pipe: &mut impl Read,
    total: &AtomicUsize,
    limit: usize,
) -> Result<Vec<u8>, GitError> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 8 * 1024];
    loop {
        let read = match pipe.read(&mut chunk) {
            Ok(0) => return Ok(bytes),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        // Reserve this chunk against one shared cap, before buffering any of it.
        let mut seen = total.load(Ordering::Relaxed);
        loop {
            let next = seen
                .checked_add(read)
                .filter(|next| *next <= limit)
                .ok_or(GitError::OutputTooLarge { limit })?;
            match total.compare_exchange_weak(seen, next, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break,
                Err(current) => seen = current,
            }
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
}

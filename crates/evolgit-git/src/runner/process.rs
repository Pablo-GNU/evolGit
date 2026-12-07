use super::{GitError, GitOutput};
use std::{
    io::{self, Read},
    process::{Child, Command, ExitStatus},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, TrySendError},
        Arc, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

pub(super) fn run(
    command: &mut Command,
    timeout: Duration,
    limit: usize,
) -> Result<(ExitStatus, GitOutput), GitError> {
    let start = Instant::now();
    let mut child = command.spawn().map_err(|error| {
        let program = || command.get_program().into();
        match error.kind() {
            io::ErrorKind::NotFound => GitError::GitNotFound { program: program() },
            io::ErrorKind::PermissionDenied => GitError::NotExecutable { program: program() },
            _ => error.into(),
        }
    })?;
    let result = collect(&mut child, start, timeout, limit);
    if result.is_err() {
        // Known gaps: Git's helpers survive this kill; descendants keep pipes open.
        let _ = child.kill();
        reap(child);
    }
    result
}

const REAPER_QUEUE: usize = 64;
static REAPER: OnceLock<Option<mpsc::SyncSender<Child>>> = OnceLock::new();

/// The sender of the one background reaper thread, started on first use.
/// `None` if the thread could not be spawned.
fn reaper() -> Option<&'static mpsc::SyncSender<Child>> {
    REAPER
        .get_or_init(|| {
            let (sender, receiver) = mpsc::sync_channel::<Child>(REAPER_QUEUE);
            thread::Builder::new()
                .name("git-reaper".into())
                .spawn(move || {
                    for mut child in receiver {
                        let _ = child.wait();
                    }
                })
                .ok()
                .map(|_| sender)
        })
        .as_ref()
}

/// Hands a killed child to the reaper thread and returns at once: a Git stuck
/// in uninterruptible I/O must not block the caller. If the queue is full or
/// the thread is gone, the child gets a single non-blocking `try_wait` (which
/// reaps it if the kill already took effect) and, if it is still running, is
/// dropped unreaped. That happens only in the pathological case of
/// `REAPER_QUEUE` children stuck at once; the OS reaps them when we exit.
fn reap(mut child: Child) {
    if let Some(sender) = reaper() {
        match sender.try_send(child) {
            Ok(()) => return,
            Err(TrySendError::Full(returned) | TrySendError::Disconnected(returned)) => {
                child = returned;
            }
        }
    }
    let _ = child.try_wait();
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

//! Streaming process execution for the write path.
//!
//! There is no overall time limit (decision Q4): a hook may run as long as it
//! needs and only [`CancelToken::cancel`] ends it. Cancel stops the whole
//! process tree: the child is started in its own process group (Unix), asked to
//! stop with SIGTERM (Git removes its own `index.lock` on SIGTERM; SIGKILL
//! would leave it behind), and killed after [`TERMINATE_GRACE`], and the group
//! is then swept with SIGKILL so hook children cannot survive. Signals go
//! through `kill(1)` so this file needs no `unsafe`.
//!
//! On Windows Git runs inside a Job Object (`windows_job.rs`, the only file in
//! the workspace allowed to use `unsafe`). Git is started suspended, assigned
//! to the job and then resumed, so no descendant can exist outside it, and
//! job membership does not depend on parent links, which MSYS/Cygwin
//! processes (Git for Windows' `sh` and what a hook starts) do not keep: a
//! `taskkill /T` on Git's PID left them running. Cancel calls
//! `TerminateJobObject`, forceful at once like `taskkill /F`, so Git may leave
//! `index.lock` (reported by the core layer, never deleted), and then counts
//! the processes still in the job. A run that ends normally clears
//! `KILL_ON_JOB_CLOSE` before the handle closes, so a descendant that
//! legitimately outlives Git is not killed; if the app dies mid-commit the OS
//! closes the handle and the commit's whole process tree dies with it. If the
//! job cannot be created or Git cannot be assigned to it (for example a
//! surrounding job that does not allow nesting), the run falls back to
//! `taskkill /T /F` on Git's PID, and a Cancel that used it adds a line saying
//! so to the stderr stream. None of the Windows paths is verified here: they
//! compile for `x86_64-pc-windows-gnu` and are verified by the Windows
//! checklist, not on Linux.
//!
//! Known limits, by design:
//! - The child has no stdin terminal (stdin is the message pipe), but it keeps
//!   the controlling terminal of this process: when the app is started from a
//!   terminal, a hook that opens `/dev/tty` reads or prompts there and waits
//!   until Cancel. Detaching it needs `setsid`, which cannot be called without
//!   `unsafe` (forbidden in this workspace) and no dependency may be added.
//!   Unverified for a desktop app launched outside a terminal.
//! - A hook worker that called `setsid` is found only through its parent
//!   links while the parent is alive when Cancel starts; one whose parent has
//!   already exited is outside Git's group and tree and is not stopped (it is
//!   reported only if it is still in the group or tree). On Windows a job
//!   catches such a worker; only the `taskkill` fallback misses it.
//! - After Git exits, output is drained until no chunk arrives for
//!   [`DRAIN_GAP`] (or [`DRAIN_TOTAL`] passes). A background child that keeps
//!   a pipe open and writes later is not read: that output is lost and
//!   `truncated` stays `false` for it, because a silent pipe holder cannot be
//!   told from one about to write.
//! - Windows: a hook that assigns its own worker to a Job Object with UI
//!   limits (`JOB_OBJECT_LIMIT_UILIMIT`...) fails, because Windows does not
//!   let a process that is already in a job join a job with UI limits, and
//!   every process Git starts is in EvolGit's job. There is no workaround
//!   while Git is contained: the job cannot allow breakaway, because the
//!   MSYS2/Cygwin runtime would then take every Git for Windows child out of
//!   it (seen on Windows). For the same reason a hook that starts a helper
//!   with `CREATE_BREAKAWAY_FROM_JOB` has that launch refused.
//! - Cancel reports only what happened to the process tree. What HEAD and the
//!   index hold afterwards is read and reported by the core layer.

#[cfg(windows)]
mod windows_job;
#[cfg(all(test, windows))]
mod windows_tests;

use crate::runner::GitError;
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

/// Asks a running write operation to stop; clones share one flag.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputStream {
    Stdout,
    Stderr,
}

/// A piece of child output, in arrival order per stream.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutputChunk {
    pub stream: OutputStream,
    pub bytes: Vec<u8>,
}

/// The tail of each stream, capped; `truncated` when older bytes were dropped.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RetainedOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}

pub(crate) enum Exit {
    Exited(ExitStatus),
    Cancelled,
    CancelIncomplete,
}

/// Maps a failure to start `program` to the typed Git error.
pub(crate) fn spawn_error(error: io::Error, program: &Path) -> GitError {
    match error.kind() {
        io::ErrorKind::NotFound => GitError::GitNotFound {
            program: program.into(),
        },
        io::ErrorKind::PermissionDenied => GitError::NotExecutable {
            program: program.into(),
        },
        _ => error.into(),
    }
}

/// How often Cancel is looked at while no output arrives.
const POLL: Duration = Duration::from_millis(10);
/// After SIGTERM, how long Git and its hooks get to stop before SIGKILL.
const TERMINATE_GRACE: Duration = Duration::from_secs(2);
/// After the process ends, how long to wait for each further chunk, and in
/// total: a descendant that keeps a pipe open must not hold the result.
const DRAIN_GAP: Duration = Duration::from_millis(250);
const DRAIN_TOTAL: Duration = Duration::from_secs(5);
const READ_CHUNK: usize = 8 * 1024;
/// Chunks queued between the readers and the callback; a slow callback slows
/// the child's pipes instead of growing memory.
const QUEUE: usize = 64;

/// Runs `command` with `input` on stdin (closed afterwards) and no TTY,
/// handing output to `on_output` as it arrives and keeping the last `retain`
/// bytes of each stream. The last element is true when a Cancel left part of
/// the process tree alive, whatever the exit.
pub(crate) fn run(
    mut command: Command,
    input: Vec<u8>,
    cancel: &CancelToken,
    retain: usize,
    kill: &Path,
    on_output: &mut dyn FnMut(OutputChunk),
) -> Result<(Exit, RetainedOutput, bool), GitError> {
    if cancel.is_cancelled() {
        return Ok((Exit::Cancelled, RetainedOutput::default(), false));
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own process group, so Cancel can signal Git and every hook child.
        command.process_group(0);
    }
    let mut containment = Containment::prepare(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| spawn_error(error, Path::new(command.get_program())))?;
    if let Err(error) = containment.attach(&child) {
        // Still suspended on Windows: it must not be left behind.
        let _ = child.kill();
        let _ = child.wait();
        return Err(error.into());
    }
    let (sender, receiver) = mpsc::sync_channel(QUEUE);
    if let Err(error) = start_io(&mut child, input, sender) {
        stop_tree(&mut child, kill, &containment);
        return Err(error.into());
    }

    let mut sink = Sink {
        retained: RetainedOutput::default(),
        limit: retain,
        on_output,
    };
    loop {
        if cancel.is_cancelled() {
            return Ok(cancelled(&mut child, kill, &containment, &receiver, sink));
        }
        match receiver.recv_timeout(POLL) {
            Ok(chunk) => sink.deliver(chunk),
            Err(RecvTimeoutError::Timeout) => {}
            // Both pipes are closed; only the exit is awaited.
            Err(RecvTimeoutError::Disconnected) => thread::sleep(POLL),
        }
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => {
                // Cancel during the drain still stops the remaining tree, once;
                // the drain itself ends by `DRAIN_TOTAL` at the latest.
                let mut survivors = None;
                drain(&receiver, &mut sink, || {
                    if survivors.is_none() && cancel.is_cancelled() {
                        survivors = Some(!stop_tree(&mut child, kill, &containment).1);
                    }
                });
                match survivors {
                    Some(_) => containment.report_fallback(&mut sink),
                    // Nothing asked to stop what is left: it may stay.
                    None => containment.release(),
                }
                let survivors = survivors.unwrap_or(false);
                return Ok((Exit::Exited(status), sink.retained, survivors));
            }
            Err(error) => {
                stop_tree(&mut child, kill, &containment);
                return Err(error.into());
            }
        }
    }
}

struct Sink<'a> {
    retained: RetainedOutput,
    limit: usize,
    on_output: &'a mut dyn FnMut(OutputChunk),
}

impl Sink<'_> {
    fn deliver(&mut self, chunk: OutputChunk) {
        let tail = match chunk.stream {
            OutputStream::Stdout => &mut self.retained.stdout,
            OutputStream::Stderr => &mut self.retained.stderr,
        };
        tail.extend_from_slice(&chunk.bytes);
        if tail.len() > self.limit {
            tail.drain(..tail.len() - self.limit);
            self.retained.truncated = true;
        }
        (self.on_output)(chunk);
    }
}

/// Writes `input` to stdin on its own thread (a hook may fill the output
/// pipes while Git has not yet read the message) and starts one reader per
/// output stream. Dropping stdin after the write closes it.
fn start_io(child: &mut Child, input: Vec<u8>, sender: SyncSender<OutputChunk>) -> io::Result<()> {
    let missing_pipe = || io::Error::other("Git pipe was not configured");
    let mut stdin = child.stdin.take().ok_or_else(missing_pipe)?;
    let stdout = child.stdout.take().ok_or_else(missing_pipe)?;
    let stderr = child.stderr.take().ok_or_else(missing_pipe)?;
    // A write error means Git stopped reading, which its exit status reports.
    thread::Builder::new().spawn(move || drop(stdin.write_all(&input)))?;
    spawn_reader(stdout, OutputStream::Stdout, sender.clone())?;
    spawn_reader(stderr, OutputStream::Stderr, sender)
}

/// Not joined: a descendant may hold the pipe open after Git is gone. The
/// thread ends at EOF, on a read error, or when the receiver is dropped.
fn spawn_reader(
    mut pipe: impl Read + Send + 'static,
    stream: OutputStream,
    sender: SyncSender<OutputChunk>,
) -> io::Result<()> {
    thread::Builder::new()
        .spawn(move || {
            let mut buffer = [0; READ_CHUNK];
            loop {
                let bytes = match pipe.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => buffer[..count].to_vec(),
                };
                if sender.send(OutputChunk { stream, bytes }).is_err() {
                    break;
                }
            }
        })
        .map(drop)
}

/// Delivers what the readers still hold after the process ended, calling
/// `each_turn` per chunk. Waiting is bounded; queued chunks are delivered
/// anyway, and `truncated` is set if some were still left.
fn drain(receiver: &Receiver<OutputChunk>, sink: &mut Sink<'_>, mut each_turn: impl FnMut()) {
    let deadline = Instant::now() + DRAIN_TOTAL;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        each_turn();
        match receiver.recv_timeout(left.min(DRAIN_GAP)) {
            Ok(chunk) => sink.deliver(chunk),
            Err(_) => break,
        }
    }
    receiver
        .try_iter()
        .take(QUEUE)
        .for_each(|chunk| sink.deliver(chunk));
    sink.retained.truncated |= receiver.try_recv().is_ok();
}

/// Stops the tree, then reports it as cancelled unless Git finished the commit
/// before the signal took effect (it exited successfully).
fn cancelled(
    child: &mut Child,
    kill: &Path,
    containment: &Containment,
    receiver: &Receiver<OutputChunk>,
    mut sink: Sink<'_>,
) -> (Exit, RetainedOutput, bool) {
    let (status, complete) = stop_tree(child, kill, containment);
    let exit = match status {
        Some(status) if status.success() => Exit::Exited(status),
        _ if complete => Exit::Cancelled,
        _ => Exit::CancelIncomplete,
    };
    drain(receiver, &mut sink, || {});
    containment.report_fallback(&mut sink);
    (exit, sink.retained, !complete)
}

/// Terminates Git and everything it started, and reaps Git. Returns its exit
/// status and whether nothing of the tree is left alive. The tree is Git's
/// process group plus the descendants found before the first signal (a hook
/// worker may have left the group with `setsid`).
fn stop_tree(
    child: &mut Child,
    kill: &Path,
    containment: &Containment,
) -> (Option<ExitStatus>, bool) {
    let running = matches!(child.try_wait(), Ok(None));
    let mut tree = live_tree(child.id(), &[]);
    // Where `/proc` does not exist (Windows) the tree is empty and survivors
    // cannot be seen without a job, so a `taskkill` that failed on a running
    // Git counts.
    let refused = !signal_tree(child, kill, &tree, false, containment) && cfg!(windows) && running;
    let deadline = Instant::now() + TERMINATE_GRACE;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Err(_) => break None,
            Ok(None) if Instant::now() >= deadline => {
                signal_tree(child, kill, &tree, true, containment);
                let _ = child.kill();
                break child.wait().ok();
            }
            Ok(None) => thread::sleep(Duration::from_millis(5)),
        }
    };
    // Git may be gone while hook children are not: sweep the tree.
    tree = live_tree(child.id(), &tree);
    signal_tree(child, kill, &tree, true, containment);
    let mut left = survivors(child, &tree, containment);
    for _ in 0..100 {
        if !left {
            break;
        }
        thread::sleep(POLL);
        left = survivors(child, &tree, containment);
    }
    (status, !left && !refused)
}

/// Whether part of the tree is still alive: the job's active processes on
/// Windows when there is one (a job that cannot be queried counts as alive),
/// otherwise `/proc`.
fn survivors(child: &Child, tree: &[u32], containment: &Containment) -> bool {
    #[cfg(windows)]
    if let Some(job) = &containment.job {
        return job.active_processes().map_or(true, |active| active > 0);
    }
    let _ = containment;
    !live_tree(child.id(), tree).is_empty()
}

/// Live processes that are `root`, in its group, among `known`, or descend
/// from any of them, read from `/proc` (empty where it does not exist).
fn live_tree(root: u32, known: &[u32]) -> Vec<u32> {
    // (pid, parent, group) of every process that is not a zombie.
    let procs: Vec<(u32, u32, u32)> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let stat = fs::read_to_string(entry.path().join("stat")).ok()?;
            // `pid (comm) state ppid pgrp ...`; comm may hold spaces and parentheses.
            let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
            let state = fields.next()?;
            let (ppid, pgrp) = (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
            (state != "Z").then_some((pid, ppid, pgrp))
        })
        .collect();
    let mut tree: Vec<u32> = (procs.iter())
        .filter(|&&(pid, _, group)| pid == root || group == root || known.contains(&pid))
        .map(|&(pid, ..)| pid)
        .collect();
    loop {
        let more: Vec<_> = (procs.iter())
            .filter(|p| tree.contains(&p.1) && !tree.contains(&p.0))
            .map(|p| p.0)
            .collect();
        if more.is_empty() {
            return tree;
        }
        tree.extend(more);
    }
}

/// Signals the group and `tree`; true when the helper ran and exited zero.
/// On Unix that is not required: some targets may be gone already, and the
/// caller checks what is left alive instead.
#[cfg(unix)]
fn signal_tree(
    child: &Child,
    kill: &Path,
    tree: &[u32],
    force: bool,
    _containment: &Containment,
) -> bool {
    let signal = if force { "KILL" } else { "TERM" };
    Command::new(kill)
        .args(["-s", signal, "--"])
        .arg(format!("-{}", child.id()))
        .args(tree.iter().map(u32::to_string))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Ends the job (forceful, whatever `force` says), or Git's tree with
/// `taskkill` when there is no job.
#[cfg(windows)]
fn signal_tree(
    child: &Child,
    _kill: &Path,
    _tree: &[u32],
    _force: bool,
    containment: &Containment,
) -> bool {
    use std::os::windows::process::CommandExt;
    if let Some(job) = &containment.job {
        return job.terminate().is_ok();
    }
    Command::new("taskkill")
        .args(["/T", "/F", "/PID"])
        .arg(child.id().to_string())
        .creation_flags(windows_job::NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// What Cancel needs besides the process group. On Unix nothing: the group
/// is the container. On Windows the job holding Git's tree, or the reason
/// there is none (the `taskkill` fallback).
#[derive(Default)]
struct Containment {
    #[cfg(windows)]
    job: Option<windows_job::Job>,
    /// Why Git is not in a job; reported if Cancel then relies on `taskkill`.
    #[cfg(windows)]
    fallback: Option<String>,
}

#[cfg(windows)]
impl Containment {
    /// Before the spawn: creates the job and sets the creation flags (the
    /// suspended start only when there is a job to attach to).
    fn prepare(command: &mut Command) -> Self {
        use std::os::windows::process::CommandExt;
        match windows_job::Job::new() {
            Ok(job) => {
                command.creation_flags(windows_job::CREATION_FLAGS);
                Self {
                    job: Some(job),
                    fallback: None,
                }
            }
            Err(error) => {
                command.creation_flags(windows_job::NO_WINDOW);
                Self::without_job("create", &error)
            }
        }
    }

    /// After the spawn: assigns the suspended Git to the job, then resumes it
    /// (also when the assignment failed, so Git never stays suspended).
    fn attach(&mut self, child: &Child) -> io::Result<()> {
        let Some(job) = &self.job else {
            return Ok(());
        };
        if let Err(error) = job.assign(child) {
            *self = Self::without_job("assign Git to", &error);
        }
        windows_job::resume(child)
    }

    fn without_job(action: &str, error: &io::Error) -> Self {
        Self {
            job: None,
            fallback: Some(format!(
                "EvolGit: could not {action} a Windows job object ({error}); \
                 Cancel used taskkill, which can leave hook child processes running.\n"
            )),
        }
    }

    /// A run that ended normally: what outlives Git is not killed on close.
    fn release(&self) {
        if let Some(job) = &self.job {
            let _ = job.release();
        }
    }

    /// Tells the user, on stderr, that Cancel relied on `taskkill`.
    fn report_fallback(&self, sink: &mut Sink<'_>) {
        if let Some(note) = &self.fallback {
            sink.deliver(OutputChunk {
                stream: OutputStream::Stderr,
                bytes: note.clone().into_bytes(),
            });
        }
    }
}

#[cfg(not(windows))]
impl Containment {
    fn prepare(_command: &mut Command) -> Self {
        Self::default()
    }

    fn attach(&mut self, _child: &Child) -> io::Result<()> {
        Ok(())
    }

    fn release(&self) {}

    fn report_fallback(&self, _sink: &mut Sink<'_>) {}
}

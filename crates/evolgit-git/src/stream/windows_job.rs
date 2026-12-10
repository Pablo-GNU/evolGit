// The only file in the workspace allowed to use `unsafe` (the workspace lint is
// `deny`; `tests/unsafe_boundary.rs` fails if another file does). Every
// `unsafe` block below carries a `// SAFETY:` comment, enforced by the lint.
#![allow(unsafe_code)]
#![warn(clippy::undocumented_unsafe_blocks)]

//! A Windows Job Object that holds one commit run's whole process tree.
//!
//! `taskkill /T` walks Windows parent links, and MSYS/Cygwin processes (Git
//! for Windows' `sh` and the commands a hook starts) do not stay linked to
//! that tree, so they were left running after Cancel. Job membership does not
//! depend on parent links: every process created by a member joins the job.
//!
//! Git is started suspended ([`CREATION_FLAGS`]), assigned with
//! [`Job::assign`] and only then resumed with [`resume`], so no descendant can
//! exist before it is in the job.
//!
//! The job has `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: when the last handle to
//! it closes, Windows kills every process still in it. While a commit runs
//! this is the crash behaviour: if the app dies mid-commit, the OS closes the
//! handle and Git and every hook process die with it (Git may leave
//! `index.lock`, as after Cancel; nothing here deletes it). A run that ends
//! normally calls [`Job::release`] first, so a descendant that legitimately
//! outlives Git (for example a daemon a hook started) is not killed.
//!
//! The job never allows breakaway (neither `JOB_OBJECT_LIMIT_BREAKAWAY_OK` nor
//! the silent kind): the MSYS2/Cygwin runtime adds `CREATE_BREAKAWAY_FROM_JOB`
//! to every process it starts when the job permits it, so Git for Windows'
//! `sh` and everything a hook runs would leave the job (seen on Windows in
//! `cancel_ends_msys_descendants…`: the descendants survived Cancel).
//! Known limit: a hook that itself starts a helper with
//! `CREATE_BREAKAWAY_FROM_JOB` has that launch refused by Windows.
//!
//! What remains: `std` cannot create a process directly inside a job, so
//! there is a window between `CreateProcess` and [`Job::assign`] in which an
//! EvolGit killed at that instant leaves Git suspended and outside the job
//! (it holds no lock and runs nothing; it is a stuck `git.exe`). It cannot be
//! closed without `unsafe` process creation; the window is kept to the spawn,
//! one assignment and the resume.

use std::{io, os::windows::io::AsRawHandle, process::Child, ptr};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
            JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
            TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        Threading::{
            OpenThread, ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME,
        },
    },
};

/// `CREATE_NO_WINDOW` (no console flash in the desktop app) and
/// `CREATE_SUSPENDED` (the main thread does not run until [`resume`]).
pub(crate) const CREATION_FLAGS: u32 = CREATE_NO_WINDOW | CREATE_SUSPENDED;
/// The flags when there is no job to wait for: the process starts running.
pub(crate) const NO_WINDOW: u32 = CREATE_NO_WINDOW;

/// Exit code given to processes ended by [`Job::terminate`].
const TERMINATED: u32 = 1;

/// Owns one Job Object handle; closing it kills what is left in the job
/// unless [`Job::release`] cleared that first.
pub(crate) struct Job(HANDLE);

impl Job {
    /// Creates an unnamed job whose processes die when its handle closes.
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: both pointers are null, which CreateJobObjectW documents as
        // default security attributes and an unnamed job; it reads nothing else.
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // From here `Drop` owns the handle, also if the limit cannot be set.
        let job = Self(handle);
        job.set_kill_on_close(true)?;
        Ok(job)
    }

    fn set_kill_on_close(&self, kill: bool) -> io::Result<()> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        if kill {
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        // SAFETY: `self.0` is a valid job handle owned by `self`; `limits` is a
        // live JOBOBJECT_EXTENDED_LIMIT_INFORMATION, the structure that
        // JobObjectExtendedLimitInformation names, and the length passed is its size.
        let ok = unsafe {
            SetInformationJobObject(
                self.0,
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )
        };
        check(ok)
    }

    /// Adds `child`, which must not have been resumed yet, to the job. Fails
    /// if Windows refuses (for example a job the app is already in does not
    /// allow nesting); the caller then falls back to `taskkill`.
    pub(crate) fn assign(&self, child: &Child) -> io::Result<()> {
        // SAFETY: `self.0` is a valid job handle owned by `self`, and the child's
        // process handle stays valid for the call because `child` is borrowed.
        let ok = unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle()) };
        check(ok)
    }

    /// Ends every process in the job at once, like `taskkill /F`: no cleanup
    /// runs in them, so Git may leave `index.lock`. Succeeds on an empty job.
    pub(crate) fn terminate(&self) -> io::Result<()> {
        // SAFETY: `self.0` is a valid job handle owned by `self`.
        let ok = unsafe { TerminateJobObject(self.0, TERMINATED) };
        check(ok)
    }

    /// How many processes of the job have not ended yet.
    pub(crate) fn active_processes(&self) -> io::Result<u32> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: `self.0` is a valid job handle owned by `self`; `info` is a live
        // JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, the structure that
        // JobObjectBasicAccountingInformation names, and the length passed is
        // its size. The returned-length pointer may be null.
        let ok = unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                ptr::from_mut(&mut info).cast(),
                size_of_val(&info) as u32,
                ptr::null_mut(),
            )
        };
        check(ok)?;
        Ok(info.ActiveProcesses)
    }

    /// Stops the job from killing its processes when the handle closes, for a
    /// run that ended normally. If this fails the tree still dies with the
    /// handle, as on a crash.
    pub(crate) fn release(&self) -> io::Result<()> {
        self.set_kill_on_close(false)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a valid handle that only `Job` owns and closes, once.
        // A failure to close leaves nothing to recover.
        unsafe { CloseHandle(self.0) };
    }
}

/// A handle closed on drop, on every path out of [`resume`].
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a valid handle that only `Handle` owns and closes, once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Lets a child started with [`CREATION_FLAGS`] run: resumes its thread. `std`
/// stable does not expose the main thread's handle, so the threads of the
/// process (exactly one, as it has not run yet) are found in a snapshot. Fails
/// if none is found or one cannot be resumed; the caller then kills Git.
pub(crate) fn resume(child: &Child) -> io::Result<()> {
    // SAFETY: TH32CS_SNAPTHREAD takes a snapshot of all threads; the process id
    // argument is ignored for it, and no pointer is passed.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let snapshot = Handle(snapshot);
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..THREADENTRY32::default()
    };
    let mut resumed = 0;
    // SAFETY: `snapshot.0` is a valid snapshot handle owned by `snapshot`; `entry`
    // is a live THREADENTRY32 with `dwSize` set, as the call requires.
    let mut more = unsafe { Thread32First(snapshot.0, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == child.id() {
            resume_thread(entry.th32ThreadID)?;
            resumed += 1;
        }
        // SAFETY: as for Thread32First above; `entry` keeps its `dwSize`.
        more = unsafe { Thread32Next(snapshot.0, &mut entry) } != 0;
    }
    if resumed == 0 {
        return Err(io::Error::other("no thread of the suspended Git was found"));
    }
    Ok(())
}

fn resume_thread(id: u32) -> io::Result<()> {
    // SAFETY: plain values only; a null result (failure) is checked below.
    let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, id) };
    if thread.is_null() {
        return Err(io::Error::last_os_error());
    }
    let thread = Handle(thread);
    // SAFETY: `thread.0` is a valid thread handle with THREAD_SUSPEND_RESUME
    // access, owned by `thread`; ResumeThread does not take ownership.
    let previous = unsafe { ResumeThread(thread.0) };
    if previous == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Windows BOOL: zero is failure, with the reason in `GetLastError`.
fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use windows_sys::Win32::System::JobObjects::{
        JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
    };

    fn limit_flags(job: &Job) -> u32 {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: `job.0` is a valid job handle; `limits` is a live
        // JOBOBJECT_EXTENDED_LIMIT_INFORMATION of the size passed, the structure
        // that JobObjectExtendedLimitInformation names; the length pointer may be null.
        let ok = unsafe {
            QueryInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                ptr::from_mut(&mut limits).cast(),
                size_of_val(&limits) as u32,
                ptr::null_mut(),
            )
        };
        check(ok).unwrap();
        limits.BasicLimitInformation.LimitFlags
    }

    /// Windows evidence: with breakaway allowed the MSYS2 runtime starts every
    /// child with `CREATE_BREAKAWAY_FROM_JOB`, the children leave the job and
    /// survive Cancel. Neither breakaway limit may ever be set.
    #[test]
    fn the_job_kills_on_close_until_released_and_never_allows_breakaway() {
        let job = Job::new().unwrap();
        let breakaway = JOB_OBJECT_LIMIT_BREAKAWAY_OK | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        assert_eq!(limit_flags(&job), JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE);
        job.release().unwrap();
        // Release clears KILL_ON_JOB_CLOSE and sets no other limit.
        assert_eq!(limit_flags(&job), 0);
        assert_eq!(limit_flags(&job) & breakaway, 0);
    }
}

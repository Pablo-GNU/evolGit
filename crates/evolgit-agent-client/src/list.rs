//! Runs `wsl.exe --list --verbose` with a deadline and hands back its raw
//! bytes. Decoding and parsing belong to `evolgit_core::wsl`: this crate does
//! not depend on the core, and the output is UTF-16LE (or UTF-8 with
//! `WSL_UTF8=1`), which only the parser decodes by content.
//!
//! Listing does not start a stopped distribution (verified on Windows, see the
//! tracker's L6).

use std::{ffi::OsString, path::Path, process::Command, time::Duration};

use evolgit_wire::error::IpcError;

use crate::{install::run_command_with, spawn_error};

/// What the listing printed, undecoded. `success` is the exit status: a Windows
/// without distributions may say so with a failing status, so the caller
/// decides what a failure means.
#[derive(Debug)]
pub struct ListOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs `<program> <prefix...> --list --verbose` for at most `timeout`. A
/// launcher that is missing or cannot be started is `wsl_unavailable`; a hung
/// one is killed and is `wsl_list_failed`. `prefix` is for a fake `wsl` in tests.
pub fn list_verbose(
    program: &Path,
    prefix: &[OsString],
    timeout: Duration,
) -> Result<ListOutput, IpcError> {
    let mut command = Command::new(program);
    command.args(prefix).args(["--list", "--verbose"]);
    let output = run_command_with(
        command,
        "Listing the WSL distributions",
        "list the distributions",
        None,
        timeout,
        |program, error| IpcError::wsl_unavailable(spawn_error(program, error).message),
    )
    // The launcher ran, so what is left (the deadline, a stream) is the listing's.
    .map_err(|error| match error.code.as_str() {
        "agent_failed" => IpcError::wsl_list_failed(error.message),
        _ => error,
    })?;
    Ok(ListOutput {
        success: output.success,
        stdout: output.stdout,
        stderr: output.stderr,
    })
}

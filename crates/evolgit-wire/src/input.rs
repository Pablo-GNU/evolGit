//! Limits and validation for untrusted input at the IPC and agent boundaries.

use evolgit_git::path::GitPath;

use crate::{base64, error::IpcError};

pub const MAX_PATH_BYTES: usize = 4096;
pub const MAX_RAW_BYTES: usize = 16 * 1024;
/// Limits of a commit plan arriving over IPC (the plan is validated again in Rust).
pub const MAX_COMMIT_MESSAGE_BYTES: usize = 1024 * 1024;
pub const MAX_CO_AUTHORS: usize = 64;
pub const MAX_CO_AUTHOR_BYTES: usize = 512;
/// Limits of a clone plan arriving over IPC (the plan is validated again in Rust).
pub const MAX_CLONE_PARENT_BYTES: usize = MAX_PATH_BYTES;
pub const MAX_CLONE_SOURCE_BYTES: usize = 4096;
pub const MAX_CLONE_FOLDER_BYTES: usize = 255;
/// Longest response line (terminator excluded) the agent writes and the client
/// accepts. The agent answers `response_too_large` instead of exceeding it, so
/// a line over it is a protocol violation.
pub const MAX_RESPONSE_LINE_BYTES: usize = 32 * 1024 * 1024;

pub fn check_repository_path(path: &str) -> Result<(), IpcError> {
    if path.len() > MAX_PATH_BYTES {
        return Err(IpcError::new(
            "invalid_path",
            "Repository path exceeds 4096 bytes",
        ));
    }
    Ok(())
}

pub fn decode_worktree_path(raw: &str) -> Result<GitPath, IpcError> {
    decode_raw_path(raw, "worktree")
}

pub fn decode_file_path(raw: &str) -> Result<GitPath, IpcError> {
    decode_raw_path(raw, "file")
}

fn decode_raw_path(raw: &str, kind: &str) -> Result<GitPath, IpcError> {
    if raw.len() > MAX_RAW_BYTES {
        return Err(IpcError::new(
            "invalid_path",
            format!("Encoded {kind} path exceeds 16 KiB"),
        ));
    }
    base64::decode(raw)
        .filter(|bytes| !bytes.is_empty() && !bytes.contains(&0))
        .map(GitPath::from)
        .ok_or_else(|| {
            IpcError::new(
                "invalid_path",
                "Expected a non-empty base64 path without NUL bytes",
            )
        })
}

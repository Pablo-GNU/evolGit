//! Wire types shared by the desktop IPC and the agent's JSON-RPC methods:
//! DTOs, their conversions from core types, the base64 path codec and the
//! input limits. The fixtures in `src-tauri/tests/fixtures/ipc` are their
//! contract.

pub mod base64;
pub mod clone;
pub mod commit;
pub mod diff;
pub mod discard;
pub mod dto;
pub mod environments;
pub mod error;
pub mod input;
pub mod output;
pub mod recent;
pub mod stage;

/// Agent JSON-RPC version. 5 covers worktree diffs, guarded staging and Discard core methods.
pub const AGENT_PROTOCOL_VERSION: u64 = 5;

#[cfg(test)]
mod tests;

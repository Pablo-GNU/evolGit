//! Wire types shared by the desktop IPC and the agent's JSON-RPC methods:
//! DTOs, their conversions from core types, the base64 path codec and the
//! input limits. The fixtures in `src-tauri/tests/fixtures/ipc` are their
//! contract.

pub mod base64;
pub mod clone;
pub mod commit;
pub mod dto;
pub mod environments;
pub mod error;
pub mod input;
pub mod output;
pub mod recent;

#[cfg(test)]
mod tests;

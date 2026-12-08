//! Wire types of the environments: where a repository is served, and the
//! environment list the user manages (Windows plus enabled WSL distributions).

use serde::{Deserialize, Serialize};

/// Where a repository is served: by native Git on the host, or by the agent of
/// a WSL distribution. The agent itself always reports `Native` (to it, Linux
/// is native); the desktop replaces it when the agent served the repository.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EnvironmentDto {
    Native,
    Wsl { distro: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EnvironmentKindDto {
    /// The host itself: Windows, or Linux on a Linux host.
    Native,
    Wsl,
}

/// `Other` covers every state that is neither running nor stopped
/// (installing, converting, a localised word).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EnvironmentStateDto {
    Running,
    Stopped,
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AgentStatusDto {
    NotEnabled,
    /// Enabled, but the agent is missing or out of date: enable it again.
    InstallNeeded,
    Starting,
    Ready,
    /// `code` is a stable IPC error code.
    Failed {
        code: String,
        message: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentEntryDto {
    /// `Windows` or `Linux` for the host, the distribution's name for WSL.
    pub name: String,
    pub kind: EnvironmentKindDto,
    pub state: EnvironmentStateDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wsl_version: Option<u8>,
    pub is_default: bool,
    /// Whether routing may use this environment. The host always is.
    pub enabled: bool,
    /// Absent for the host: native Git needs no agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentStatusDto>,
}

/// The answer of `enable_environment`: the plan when the call carried no valid
/// confirmation (nothing was done), the environment once it is enabled.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EnableEnvironmentDto {
    Plan {
        distro: String,
        /// The distribution is stopped and enabling will start it.
        will_start: bool,
        agent_version: String,
        /// Where the agent will be installed; `~` is the distribution's home.
        agent_path: String,
        /// Send it back to `enable_environment` to confirm. Single use.
        confirmation: String,
    },
    Enabled {
        environment: EnvironmentEntryDto,
    },
}

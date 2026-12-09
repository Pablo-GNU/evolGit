//! Wire types of the environments: where a repository is served, and the
//! environment list the user manages (Windows plus enabled WSL distributions).

use serde::{Deserialize, Serialize};

use crate::dto::GitDto;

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
    /// Not enabled and nothing known about its agent: the distribution is
    /// stopped (checking would start it) or it could not be checked.
    NotChecked,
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
    /// Another tool (Docker Desktop, Rancher Desktop) created and uses this
    /// distribution: it cannot be enabled (`tool_owned_distribution`).
    pub tool_owned: bool,
    /// The tool that owns it; present exactly when `tool_owned`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The Git the distribution's agent reported in its `hello`. Present only
    /// while that agent is ready: it is never guessed, and nothing is started
    /// to find out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git: Option<GitDto>,
    /// The agent version installed in the distribution, when known: what the
    /// ready agent reported in its `hello`, or else what this app last
    /// installed there. Absent when unknown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_version: Option<String>,
    /// Present with `agent_version`: it differs from the version this app bundles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_update_available: Option<bool>,
    /// Only on the host entry: how many tool-owned distributions were left out
    /// of this answer because they were not asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden_tool_owned: Option<u32>,
    /// Only on the host entry of a Windows whose WSL could not be listed: why
    /// (`wsl_unavailable` or `wsl_list_failed`). The host and the distributions
    /// that are enabled are still listed; the problem rides on the host entry
    /// because the answer is a list and cannot gain a field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wsl_problem: Option<WslProblemDto>,
}

/// Why WSL could not be listed: a stable IPC error code and its message.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WslProblemDto {
    /// `wsl_unavailable` (no `wsl.exe`) or `wsl_list_failed` (it failed).
    pub code: String,
    pub message: String,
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

/// The answer of `install_agent`: the plan when the call carried no valid
/// confirmation (nothing was done), the environment once the agent is
/// installed. Installing never enables the distribution.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InstallAgentDto {
    Plan {
        distro: String,
        /// The distribution is stopped and installing will start it.
        will_start: bool,
        agent_version: String,
        /// Where the agent will be installed; `~` is the distribution's home.
        agent_path: String,
        /// Send it back to `install_agent` to confirm. Single use; a
        /// confirmation of `enable_environment` does not work here.
        confirmation: String,
    },
    Installed {
        environment: EnvironmentEntryDto,
    },
}

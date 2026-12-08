//! The environment commands: which environments exist (Windows plus the WSL
//! distributions `wsl.exe` lists; on a Linux host just Linux), which of them
//! the user enabled, and what each one's agent is doing.
//!
//! Enabling is two steps: a call without a valid confirmation returns the
//! plan and does nothing; the confirmation the plan carries installs the agent
//! (which may start the distribution) and creates the long-lived client.
//! Disabling drops the client and revokes its open repositories; the agent
//! stays installed.
//!
//! The enabled set is kept for the app session only: the repository has no
//! settings store yet.

use std::sync::{Mutex, MutexGuard, PoisonError};

use evolgit_agent_client::{
    install_path_hint, list_verbose, AgentBundle, AgentClient, AgentState, Installer,
    AGENT_VERSION, DEFAULT_REQUEST_TIMEOUT,
};
use evolgit_core::{
    wsl::{decode_wsl_output, parse_list_verbose, Distribution, DistributionState},
    Host,
};

use super::{
    dto::{
        AgentStatusDto, EnableEnvironmentDto, EnvironmentEntryDto, EnvironmentKindDto,
        EnvironmentStateDto,
    },
    error::IpcError,
    handlers::{AppState, WslAgents},
};

/// How much of what `wsl.exe` printed goes into an error message.
const OUTPUT_IN_MESSAGE: usize = 512;

/// The state the environment commands share, behind one lock.
#[derive(Default)]
pub(super) struct Environments(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    /// The latest detection; `rescan_environments` refreshes it.
    detected: Option<Vec<Distribution>>,
    /// Confirmations handed out by a plan and not used yet: (distribution, token).
    /// One per distribution, so the list cannot grow past the distributions.
    plans: Vec<(String, String)>,
    /// Distributions whose confirmed enabling is running.
    enabling: Vec<InProgress>,
}

struct InProgress {
    distro: String,
    /// `disable_environment` was called meanwhile: the enabling must not finish.
    disabled: bool,
}

impl Environments {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Plain data: a panic elsewhere cannot leave it half-updated.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_enabling(&self, distro: &str) -> bool {
        self.lock()
            .enabling
            .iter()
            .any(|enabling| enabling.distro.eq_ignore_ascii_case(distro))
    }

    /// A new confirmation for `distro`; an earlier one stops working. It is 128
    /// random bits from the operating system, as 32 hexadecimal digits: the plan
    /// is the only way to get one, so it must not be guessable.
    fn plan(&self, distro: &str) -> Result<String, IpcError> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|error| {
            IpcError::new(
                "internal_error",
                format!("Could not create a confirmation: {error}"),
            )
        })?;
        let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut inner = self.lock();
        inner
            .plans
            .retain(|(name, _)| !name.eq_ignore_ascii_case(distro));
        inner.plans.push((distro.into(), token.clone()));
        Ok(token)
    }

    /// Tells a running enabling of `distro`, if any, that it was disabled.
    fn cancel_enabling(&self, distro: &str) {
        for enabling in &mut self.lock().enabling {
            if enabling.distro.eq_ignore_ascii_case(distro) {
                enabling.disabled = true;
            }
        }
    }

    /// True once per token, and only for the distribution it was issued for.
    fn take_plan(&self, distro: &str, token: &str) -> bool {
        let mut inner = self.lock();
        let before = inner.plans.len();
        inner
            .plans
            .retain(|(name, issued)| !(name.eq_ignore_ascii_case(distro) && issued == token));
        inner.plans.len() != before
    }
}

/// Marks a distribution as being enabled until it is dropped.
struct Enabling<'a> {
    environments: &'a Environments,
    distro: String,
}

impl<'a> Enabling<'a> {
    fn begin(environments: &'a Environments, distro: &str) -> Result<Self, IpcError> {
        let mut inner = environments.lock();
        if inner
            .enabling
            .iter()
            .any(|enabling| enabling.distro.eq_ignore_ascii_case(distro))
        {
            return Err(IpcError::agent_failed(format!(
                "{distro} is already being enabled"
            )));
        }
        inner.enabling.push(InProgress {
            distro: distro.into(),
            disabled: false,
        });
        Ok(Self {
            environments,
            distro: distro.into(),
        })
    }

    /// Makes `client` the distribution's, unless it was disabled while this
    /// enabling ran: then the client is dropped (its agent process ends) and
    /// nothing is enabled. The check and the registration share the lock that
    /// `disable_environment` takes to say so, so one of the two always wins
    /// cleanly: a disabling that comes later removes the client registered here.
    fn register(&self, wsl: &WslAgents, client: AgentClient) -> Result<(), IpcError> {
        let inner = self.environments.lock();
        let disabled = inner.enabling.iter().any(|enabling| {
            enabling.disabled && enabling.distro.eq_ignore_ascii_case(&self.distro)
        });
        if disabled {
            return Err(IpcError::agent_failed(format!(
                "{} was disabled while its agent was being installed; it was not enabled",
                self.distro
            )));
        }
        wsl.enable(&self.distro, client);
        Ok(())
    }
}

impl Drop for Enabling<'_> {
    fn drop(&mut self) {
        let distro = &self.distro;
        self.environments
            .lock()
            .enabling
            .retain(|enabling| !enabling.distro.eq_ignore_ascii_case(distro));
    }
}

/// The environments, from the latest detection (made now if there is none).
/// Tool-owned distributions (`docker-desktop`...) are left out unless
/// `include_tool_owned`, or enabled.
pub fn list_environments(
    state: &AppState,
    include_tool_owned: bool,
) -> Result<Vec<EnvironmentEntryDto>, IpcError> {
    let detected = match state.host {
        Host::Linux => Vec::new(),
        Host::Windows => {
            let cached = state.environments.lock().detected.clone();
            match cached {
                Some(detected) => detected,
                None => detect(state)?,
            }
        }
    };
    Ok(entries(state, &detected, include_tool_owned))
}

/// Runs the detection again, then answers like `list_environments`.
pub fn rescan_environments(
    state: &AppState,
    include_tool_owned: bool,
) -> Result<Vec<EnvironmentEntryDto>, IpcError> {
    let detected = match state.host {
        Host::Linux => Vec::new(),
        Host::Windows => detect(state)?,
    };
    Ok(entries(state, &detected, include_tool_owned))
}

/// Without a valid `confirmation`: the plan, and nothing else happens (not even
/// the distribution starts). With the confirmation the plan returned: installs
/// the agent, which may start the distribution, and enables it. Enabling again
/// reinstalls and replaces the client, which is how a missing or outdated agent
/// is repaired. Run it off the UI thread: it waits for `wsl.exe`.
pub fn enable_environment(
    state: &AppState,
    name: String,
    confirmation: Option<String>,
) -> Result<EnableEnvironmentDto, IpcError> {
    require_windows(state)?;
    // Fresh, so that the plan says whether the distribution is stopped now.
    let distro = find(&detect(state)?, &name)?;
    let bundle = open_bundle(state)?;
    let confirmed =
        confirmation.is_some_and(|token| state.environments.take_plan(&distro.name, &token));
    if !confirmed {
        return Ok(EnableEnvironmentDto::Plan {
            will_start: distro.state == DistributionState::Stopped,
            confirmation: state.environments.plan(&distro.name)?,
            distro: distro.name,
            agent_version: AGENT_VERSION.into(),
            agent_path: install_path_hint(AGENT_VERSION),
        });
    }

    let enabling = Enabling::begin(&state.environments, &distro.name)?;
    let program = &state.wsl_program;
    let installer = Installer::via(
        &program.program,
        &program.prefix,
        &distro.name,
        AGENT_VERSION,
    );
    let installed = installer.install(&bundle, None)?;
    let client = AgentClient::new(installer.launcher(&installed));
    // The installer already ran the agent once; a failure now shows up as the
    // agent's status, with its reason.
    let _ = client.ensure_started();
    enabling.register(&state.wsl, client)?;
    state.revoke(&distro.name)?;
    drop(enabling);
    Ok(EnableEnvironmentDto::Enabled {
        environment: entry(state, &distro),
    })
}

/// Drops the client of the distribution and revokes the repositories it was
/// serving. The agent stays installed. An enabling that is still running ends
/// without enabling (`agent_failed`, "was disabled"): the disabling wins.
/// Disabling what is not enabled does nothing. It never runs `wsl.exe`, so it
/// works when detection does not.
pub fn disable_environment(state: &AppState, name: String) -> Result<(), IpcError> {
    // First: an enabling that registers after this removes nothing, but it
    // checks the flag under the lock this takes, and so refuses.
    state.environments.cancel_enabling(&name);
    state.wsl.disable(&name);
    state.revoke(&name)
}

fn require_windows(state: &AppState) -> Result<(), IpcError> {
    match state.host {
        Host::Windows => Ok(()),
        Host::Linux => Err(IpcError::wsl_unavailable(
            "WSL distributions exist only on a Windows host",
        )),
    }
}

fn find(detected: &[Distribution], name: &str) -> Result<Distribution, IpcError> {
    detected
        .iter()
        .find(|distro| distro.name.eq_ignore_ascii_case(name))
        .cloned()
        .ok_or_else(|| {
            IpcError::distro_not_found(format!("There is no WSL distribution named {name:?}"))
        })
}

fn open_bundle(state: &AppState) -> Result<AgentBundle, IpcError> {
    let Some(path) = &state.agent_bundle else {
        return Err(IpcError::agent_failed(
            "This build of EvolGit does not include the agent",
        ));
    };
    AgentBundle::open(path).map_err(|error| {
        IpcError::agent_failed(format!(
            "Could not read the bundled agent {}: {error}",
            path.display()
        ))
    })
}

/// Runs `wsl.exe --list --verbose` and remembers the result.
fn detect(state: &AppState) -> Result<Vec<Distribution>, IpcError> {
    let program = &state.wsl_program;
    let output = list_verbose(&program.program, &program.prefix, DEFAULT_REQUEST_TIMEOUT)?;
    let printed = if output.stdout.is_empty() {
        &output.stderr
    } else {
        &output.stdout
    };
    let unreadable =
        |reason: String| IpcError::wsl_unavailable(format!("wsl.exe --list --verbose: {reason}"));
    let text = decode_wsl_output(printed).map_err(|error| unreadable(error.to_string()))?;
    if !output.success {
        return Err(unreadable(format!(
            "failed: {}",
            text.trim()
                .chars()
                .take(OUTPUT_IN_MESSAGE)
                .collect::<String>()
        )));
    }
    let detected = parse_list_verbose(&text).map_err(|error| unreadable(error.to_string()))?;
    state.environments.lock().detected = Some(detected.clone());
    Ok(detected)
}

fn entries(
    state: &AppState,
    detected: &[Distribution],
    include_tool_owned: bool,
) -> Vec<EnvironmentEntryDto> {
    let host = match state.host {
        Host::Windows => "Windows",
        Host::Linux => "Linux",
    };
    let mut entries = vec![EnvironmentEntryDto {
        name: host.into(),
        kind: EnvironmentKindDto::Native,
        state: EnvironmentStateDto::Running,
        wsl_version: None,
        is_default: false,
        enabled: true,
        agent: None,
    }];
    let enabled = state.wsl.enabled();
    let is_enabled = |name: &str| enabled.iter().any(|on| on.eq_ignore_ascii_case(name));
    entries.extend(
        detected
            .iter()
            .filter(|distro| {
                include_tool_owned || !distro.is_tool_owned() || is_enabled(&distro.name)
            })
            .map(|distro| entry(state, distro)),
    );
    // Enabled, yet no longer listed (unregistered meanwhile): keep it visible,
    // so that it can be disabled.
    entries.extend(
        enabled
            .iter()
            .filter(|name| {
                !detected
                    .iter()
                    .any(|distro| distro.name.eq_ignore_ascii_case(name))
            })
            .map(|name| EnvironmentEntryDto {
                name: name.clone(),
                kind: EnvironmentKindDto::Wsl,
                state: EnvironmentStateDto::Other,
                wsl_version: None,
                is_default: false,
                enabled: true,
                agent: Some(agent_status(state, name)),
            }),
    );
    entries
}

fn entry(state: &AppState, distro: &Distribution) -> EnvironmentEntryDto {
    EnvironmentEntryDto {
        name: distro.name.clone(),
        kind: EnvironmentKindDto::Wsl,
        state: match distro.state {
            DistributionState::Running => EnvironmentStateDto::Running,
            DistributionState::Stopped => EnvironmentStateDto::Stopped,
            _ => EnvironmentStateDto::Other,
        },
        wsl_version: Some(distro.wsl_version),
        is_default: distro.is_default,
        enabled: state.wsl.get(&distro.name).is_some(),
        agent: Some(agent_status(state, &distro.name)),
    }
}

/// Waits for a request of that distribution's agent that is in flight (at most
/// its timeout), because the client answers one thing at a time.
fn agent_status(state: &AppState, name: &str) -> AgentStatusDto {
    if state.environments.is_enabling(name) {
        return AgentStatusDto::Starting;
    }
    let Some(client) = state.wsl.get(name) else {
        return AgentStatusDto::NotEnabled;
    };
    match client.state() {
        AgentState::Ready => AgentStatusDto::Ready,
        AgentState::Stopped => AgentStatusDto::Starting,
        AgentState::Dead => match client.last_error() {
            // The agent has to be installed again.
            Some(error) if matches!(&*error.code, "agent_not_installed" | "protocol_mismatch") => {
                AgentStatusDto::InstallNeeded
            }
            Some(error) => AgentStatusDto::Failed {
                code: error.code,
                message: error.message,
            },
            None => AgentStatusDto::Failed {
                code: "agent_failed".into(),
                message: "The EvolGit agent is not running".into(),
            },
        },
    }
}

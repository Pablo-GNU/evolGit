//! The environment commands: which environments exist (Windows plus the WSL
//! distributions `wsl.exe` lists; on a Linux host just Linux), which of them
//! the user enabled, and what each one's agent is doing.
//!
//! Installing the agent without enabling (`install_agent`) is the same two
//! steps and the same rules, with its own confirmations (an enabling's does not
//! confirm it, nor the other way round); it does not enable a distribution, but
//! restarts an enabled client if its agent was replaced or was not running.
//!
//! Enabling is two steps: a call without a valid confirmation returns the
//! plan and does nothing; the confirmation the plan carries installs the agent
//! (which may start the distribution) and creates the long-lived client.
//! Disabling drops the client and revokes its open repositories; the agent
//! stays installed.
//!
//! The enabled set is kept for the app session only: the repository has no
//! settings store yet.

use std::{
    sync::{mpsc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use evolgit_agent_client::{
    install_path_hint, list_verbose, AgentBundle, AgentClient, AgentState, Installed, Installer,
    AGENT_VERSION, DEFAULT_REQUEST_TIMEOUT,
};
use evolgit_core::{
    wsl::{decode_wsl_output, parse_list_verbose, tool_owner, Distribution, DistributionState},
    Host,
};

use super::{
    dto::{
        AgentStatusDto, EnableEnvironmentDto, EnvironmentEntryDto, EnvironmentKindDto,
        EnvironmentStateDto, GitDto, InstallAgentDto, WslProblemDto,
    },
    error::IpcError,
    handlers::{AppState, WslAgents},
};

/// How long a whole rescan may take, probes included.
pub(super) const DEFAULT_SCAN_BUDGET: Duration = Duration::from_secs(60);

/// How much of what `wsl.exe` printed goes into an error message.
const OUTPUT_IN_MESSAGE: usize = 512;

/// The state the environment commands share, behind one lock.
#[derive(Default)]
pub(super) struct Environments(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    /// The latest detection; `rescan_environments` refreshes it.
    detected: Option<Vec<Distribution>>,
    /// Counts the detections stored in `detected`.
    generation: u64,
    /// Confirmations handed out by a plan and not used yet: (distribution, token,
    /// will_start, operation). One per distribution, so the list cannot grow past
    /// the distributions; a token only confirms the operation that planned it.
    plans: Vec<(String, String, bool, Operation)>,
    /// Distributions whose confirmed enabling or install is running.
    enabling: Vec<InProgress>,
    /// What the read-only check of `check_agents` found, per distribution; a new
    /// scan replaces all of it, a plan's detection does not touch it.
    probes: Vec<(String, Probe)>,
    /// Counts the scans: a probe that finishes after a newer scan began is dropped.
    scan: u64,
    /// The agent version this app last installed in each distribution: (distribution, version).
    installed: Vec<(String, String)>,
}

/// What a plan is for: both install the agent, only one enables.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Operation {
    Enable,
    InstallAgent,
}

/// The outcome of looking, read-only, for the installed agent.
#[derive(Clone)]
enum Probe {
    Installed {
        version: String,
        rebuilt: bool,
    },
    NotInstalled,
    /// It could not be checked (the distribution did not answer in time...).
    Failed,
}

struct InProgress {
    distro: String,
    operation: Operation,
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

    fn record_install(&self, distro: &str, version: &str) {
        let mut inner = self.lock();
        inner
            .installed
            .retain(|(name, _)| !name.eq_ignore_ascii_case(distro));
        inner.installed.push((distro.into(), version.into()));
        // A pre-install checksum no longer describes the installed agent.
        inner
            .probes
            .retain(|(name, _)| !name.eq_ignore_ascii_case(distro));
    }

    /// The agent is confirmed missing: what this app installed there is gone.
    fn forget_install(&self, distro: &str) {
        self.lock()
            .installed
            .retain(|(name, _)| !name.eq_ignore_ascii_case(distro));
    }

    /// What the check found, if it ran for the current detection.
    fn probe(&self, distro: &str) -> Option<Probe> {
        self.lock()
            .probes
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(distro))
            .map(|(_, probe)| probe.clone())
    }

    fn installed_version(&self, distro: &str) -> Option<String> {
        self.lock()
            .installed
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(distro))
            .map(|(_, version)| version.clone())
    }

    /// A new confirmation for `distro`; an earlier one stops working. It is 128
    /// random bits from the operating system, as 32 hexadecimal digits: the plan
    /// is the only way to get one, so it must not be guessable.
    fn plan(
        &self,
        distro: &str,
        will_start: bool,
        operation: Operation,
    ) -> Result<String, IpcError> {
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
            .retain(|(name, ..)| !name.eq_ignore_ascii_case(distro));
        inner
            .plans
            .push((distro.into(), token.clone(), will_start, operation));
        Ok(token)
    }

    /// Tells a running enabling of `distro`, if any, that it was disabled, and
    /// kills its pending confirmations.
    fn cancel_enabling(&self, distro: &str) {
        let mut inner = self.lock();
        inner
            .plans
            .retain(|(name, ..)| !name.eq_ignore_ascii_case(distro));
        for enabling in &mut inner.enabling {
            if enabling.distro.eq_ignore_ascii_case(distro) {
                enabling.disabled = true;
            }
        }
    }

    /// Consumes the confirmation `token` of `distro` and marks the call as
    /// being enabled in one step, under the lock `disable_environment` takes: a
    /// disabling either kills the token before, or flags the call after. `None`
    /// when the token is not a pending one for that distribution. The guard
    /// gives the token back if the call ends before it started installing.
    /// Also returns the plan's `will_start`.
    fn claim(
        &self,
        distro: &str,
        token: &str,
        operation: Operation,
    ) -> Result<Option<(Enabling<'_>, bool)>, IpcError> {
        let mut inner = self.lock();
        let Some(at) = inner.plans.iter().position(|(name, issued, _, planned)| {
            name.eq_ignore_ascii_case(distro) && issued == token && *planned == operation
        }) else {
            return Ok(None);
        };
        let planned = &inner.plans[at].0;
        if let Some(running) = inner
            .enabling
            .iter()
            .find(|enabling| enabling.distro.eq_ignore_ascii_case(planned))
        {
            // An enabling against an enabling keeps its own wording.
            let enables = running.operation == Operation::Enable && operation == Operation::Enable;
            return Err(IpcError::agent_failed(if enables {
                format!("{planned} is already being enabled")
            } else {
                format!("{planned} is already being enabled or having its agent installed")
            }));
        }
        let (name, token, will_start, _) = inner.plans.remove(at);
        inner.enabling.push(InProgress {
            distro: name.clone(),
            operation,
            disabled: false,
        });
        let enabling = Enabling {
            environments: self,
            distro: name.clone(),
            operation,
            claimed: Some((token, will_start)),
        };
        Ok(Some((enabling, will_start)))
    }
}

/// Marks a distribution as being enabled until it is dropped.
struct Enabling<'a> {
    environments: &'a Environments,
    distro: String,
    operation: Operation,
    /// The confirmation the call consumed, until `commit`.
    claimed: Option<(String, bool)>,
}

impl Enabling<'_> {
    /// The install starts: the confirmation is spent from here on.
    fn commit(&mut self) {
        self.claimed = None;
    }

    /// Makes `client` the distribution's, unless it was disabled while this
    /// enabling ran: then the client is dropped (its agent process ends) and
    /// nothing is enabled. The check and the registration share the lock that
    /// `disable_environment` takes to say so, so one of the two always wins
    /// cleanly: a disabling that comes later removes the client registered here.
    /// The distribution is then known to be running, in the detection too, but
    /// only if that detection is still the one this enabling started from
    /// (`generation`): a later rescan knows better.
    fn register(
        &self,
        wsl: &WslAgents,
        client: AgentClient,
        generation: u64,
    ) -> Result<(), IpcError> {
        let mut inner = self.environments.lock();
        self.ensure_not_disabled(&inner)?;
        wsl.enable(&self.distro, client);
        self.mark_running(&mut inner, generation);
        Ok(())
    }

    /// The install ran in the distribution, so it is running; recorded in the
    /// detection too, only if that is still the one this call started from.
    fn mark_running(&self, inner: &mut Inner, generation: u64) {
        if inner.generation == generation {
            for known in inner.detected.iter_mut().flatten() {
                if known.name == self.distro {
                    known.state = DistributionState::Running;
                }
            }
        }
    }

    /// An install that registers no client ends here: nothing to check for a
    /// disabling, which only had a say before the install started.
    fn installed(&self, generation: u64) {
        let mut inner = self.environments.lock();
        self.mark_running(&mut inner, generation);
    }

    fn ensure_not_disabled(&self, inner: &Inner) -> Result<(), IpcError> {
        let disabled = inner.enabling.iter().any(|enabling| {
            enabling.disabled && enabling.distro.eq_ignore_ascii_case(&self.distro)
        });
        if disabled {
            return Err(IpcError::agent_failed(format!(
                "{} was disabled while it was being enabled; it was not enabled",
                self.distro
            )));
        }
        Ok(())
    }
}

impl Drop for Enabling<'_> {
    fn drop(&mut self) {
        let distro = &self.distro;
        let mut inner = self.environments.lock();
        let disabled = inner
            .enabling
            .iter()
            .any(|enabling| enabling.disabled && enabling.distro.eq_ignore_ascii_case(distro));
        inner
            .enabling
            .retain(|enabling| !enabling.distro.eq_ignore_ascii_case(distro));
        // Ended before installing, and not by a disabling: the user may retry
        // with the same confirmation, unless a newer plan replaced it.
        if let Some((token, will_start)) = self.claimed.take() {
            let replaced = inner
                .plans
                .iter()
                .any(|(name, ..)| name.eq_ignore_ascii_case(distro));
            if !disabled && !replaced {
                inner
                    .plans
                    .push((distro.clone(), token, will_start, self.operation));
            }
        }
    }
}

/// The environments, from the latest detection (made now if there is none).
/// Tool-owned distributions (`docker-desktop`...) are left out unless
/// `include_tool_owned`, enabled or not. On a Windows whose WSL cannot be
/// listed (`wsl_unavailable`, `wsl_list_failed`) Windows is still listed, with
/// the reason on its entry (`wslProblem`).
pub fn list_environments(
    state: &AppState,
    include_tool_owned: bool,
) -> Result<Vec<EnvironmentEntryDto>, IpcError> {
    let (detected, problem) = match state.host {
        Host::Linux => (Vec::new(), None),
        Host::Windows => {
            // Listing never runs anything inside a distribution (`wsl.exe
            // --exec` starts a stopped one): what an earlier rescan found is
            // reused, and what it did not find is "not checked".
            let cached = state.environments.lock().detected.clone();
            match cached {
                Some(detected) => (detected, None),
                None => match detect(state) {
                    Ok((detected, _)) => (detected, None),
                    Err(error) => (Vec::new(), Some(wsl_problem(error)?)),
                },
            }
        }
    };
    Ok(entries(state, &detected, include_tool_owned, problem))
}

/// Runs the detection again, looks for the agent in the running distributions
/// (the only place that does, because the user asked for it), then answers
/// like `list_environments`.
pub fn rescan_environments(
    state: &AppState,
    include_tool_owned: bool,
) -> Result<Vec<EnvironmentEntryDto>, IpcError> {
    // The budget covers the whole rescan, the initial listing included.
    let began = Instant::now();
    #[cfg(test)]
    thread::sleep(state.scan_entry_delay);
    let (detected, problem) = match state.host {
        Host::Linux => (Vec::new(), None),
        Host::Windows => {
            // What is left of the budget now, not the whole of it: time may
            // have passed since the rescan began. Nothing left: no listing.
            let left = state.scan_budget.saturating_sub(began.elapsed());
            let listed = if left.is_zero() {
                Err(IpcError::wsl_list_failed(
                    "wsl.exe --list --verbose: the rescan's time ran out before it started",
                ))
            } else {
                detect_within(state, left.min(DEFAULT_REQUEST_TIMEOUT))
            };
            match listed {
                Ok((detected, _)) => (scan(state, detected, began), None),
                Err(error) => {
                    // The detection cached by an earlier success is stale now:
                    // the next list must look again and report the problem.
                    state.environments.lock().detected = None;
                    (Vec::new(), Some(wsl_problem(error)?))
                }
            }
        }
    };
    Ok(entries(state, &detected, include_tool_owned, problem))
}

/// A listing that failed because of WSL itself is a problem to report next to
/// the host; any other error stays an error.
fn wsl_problem(error: IpcError) -> Result<WslProblemDto, IpcError> {
    match &*error.code {
        "wsl_unavailable" | "wsl_list_failed" => Ok(WslProblemDto {
            code: error.code,
            message: error.message,
        }),
        _ => Err(error),
    }
}

/// What `enable_environment` and `install_agent` do before they differ.
enum Step<'a> {
    /// No valid confirmation: nothing was done, this is what to answer.
    Plan {
        distro: String,
        will_start: bool,
        confirmation: String,
    },
    /// The confirmation was valid and consumed; the call is marked as running.
    Confirmed {
        enabling: Enabling<'a>,
        distro: Distribution,
        bundle: AgentBundle,
        generation: u64,
    },
}

/// Without a valid `confirmation` of `operation`: the plan, and nothing else
/// happens (not even the distribution starts). With one: the call is marked as
/// running, in one step, so that a disabling at any later point wins; an error
/// before the install gives the token back.
fn begin<'a>(
    state: &'a AppState,
    name: &str,
    confirmation: Option<String>,
    operation: Operation,
) -> Result<Step<'a>, IpcError> {
    require_windows(state)?;
    // Decided by the name alone: nothing is listed, planned or run for a
    // distribution that belongs to another tool.
    if let Some(owner) = tool_owner(name) {
        return Err(IpcError::tool_owned_distribution(format!(
            "{name} is managed by {owner} and cannot be used with EvolGit"
        )));
    }
    let confirmed = match confirmation {
        Some(token) => state.environments.claim(name, &token, operation)?,
        None => None,
    };
    // Fresh, so that the plan says whether the distribution is stopped now.
    let (detected, generation) = detect(state)?;
    let distro = find(&detected, name)?;
    let bundle = open_bundle(state)?;
    let will_start = distro.state == DistributionState::Stopped;
    // Confirmed, and no start that the plan did not disclose.
    let enabling =
        confirmed.and_then(|(enabling, planned)| (planned || !will_start).then_some(enabling));
    let Some(enabling) = enabling else {
        return Ok(Step::Plan {
            will_start,
            confirmation: state
                .environments
                .plan(&distro.name, will_start, operation)?,
            distro: distro.name,
        });
    };
    Ok(Step::Confirmed {
        enabling,
        distro,
        bundle,
        generation,
    })
}

/// Installs the bundled agent in `distro` (which may start it) and remembers
/// the version. A disabling that came before ends the call here.
fn install(
    state: &AppState,
    enabling: &mut Enabling<'_>,
    distro: &Distribution,
    bundle: &AgentBundle,
) -> Result<(Installer, Installed), IpcError> {
    enabling.ensure_not_disabled(&state.environments.lock())?;
    enabling.commit();
    let program = &state.wsl_program;
    let installer = Installer::via(
        &program.program,
        &program.prefix,
        &distro.name,
        AGENT_VERSION,
    );
    let installed = installer.install(bundle)?;
    state
        .environments
        .record_install(&distro.name, &installed.version);
    Ok((installer, installed))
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
    let step = begin(state, &name, confirmation, Operation::Enable)?;
    let Step::Confirmed {
        mut enabling,
        mut distro,
        bundle,
        generation,
    } = step
    else {
        let Step::Plan {
            distro,
            will_start,
            confirmation,
        } = step
        else {
            unreachable!("the step is a plan or confirmed");
        };
        return Ok(EnableEnvironmentDto::Plan {
            distro,
            will_start,
            confirmation,
            agent_version: AGENT_VERSION.into(),
            agent_path: install_path_hint(AGENT_VERSION),
        });
    };
    let (installer, installed) = install(state, &mut enabling, &distro, &bundle)?;
    distro.state = DistributionState::Running;
    let client = AgentClient::new(installer.launcher(&installed));
    // The installer already ran the agent once. A failure now shows up as the
    // agent's status, with its reason, unless a client that works is already
    // serving this distribution: that one stays, with its open repositories,
    // until a replacement has passed its handshake.
    if let Err(error) = client.ensure_started() {
        let serving = state
            .wsl
            .get(&distro.name)
            .is_some_and(|previous| previous.state() == AgentState::Ready);
        if serving {
            return Err(IpcError::new(
                &error.code,
                format!(
                    "{} (the agent that was already running stays in use)",
                    error.message
                ),
            ));
        }
    }
    enabling.register(&state.wsl, client, generation)?;
    state.revoke(&distro.name)?;
    drop(enabling);
    Ok(EnableEnvironmentDto::Enabled {
        environment: entry(state, &distro),
    })
}

/// The same two steps as `enable_environment`, with its own confirmations, but
/// a distribution that was not enabled stays so. An enabled distribution
/// starts serving with the replacement after it handshakes; reinstalling
/// leaves a working client alone if it already runs the installed build.
/// Run it off the UI thread.
pub fn install_agent(
    state: &AppState,
    name: String,
    confirmation: Option<String>,
) -> Result<InstallAgentDto, IpcError> {
    let step = begin(state, &name, confirmation, Operation::InstallAgent)?;
    let Step::Confirmed {
        mut enabling,
        mut distro,
        bundle,
        generation,
    } = step
    else {
        let Step::Plan {
            distro,
            will_start,
            confirmation,
        } = step
        else {
            unreachable!("the step is a plan or confirmed");
        };
        return Ok(InstallAgentDto::Plan {
            distro,
            will_start,
            confirmation,
            agent_version: AGENT_VERSION.into(),
            agent_path: install_path_hint(AGENT_VERSION),
        });
    };
    let (installer, installed) = install(state, &mut enabling, &distro, &bundle)?;
    distro.state = DistributionState::Running;
    let restarted = restart_client_after_install(state, &distro.name, &installer, &installed);
    enabling.installed(generation);
    restarted?;
    drop(enabling);
    Ok(InstallAgentDto::Installed {
        environment: entry(state, &distro),
    })
}

/// Restart a broken client or replace a working one when an install (this
/// one or an earlier attempt) left a new binary on disk. A distribution that
/// was not enabled or was disabled meanwhile gets nothing.
fn restart_client_after_install(
    state: &AppState,
    distro: &str,
    installer: &Installer,
    installed: &Installed,
) -> Result<(), IpcError> {
    let Some(old) = state.wsl.get(distro) else {
        return Ok(());
    };
    if installed.copied {
        old.mark_binary_replaced();
    }
    let previous = old.snapshot();
    let was_ready = previous.state == AgentState::Ready;
    if was_ready && !previous.needs_restart {
        return Ok(());
    }
    let client = AgentClient::new(installer.launcher(installed));
    let started = client.ensure_started();
    if old.state() == AgentState::Ready {
        // A broken client that recovered meanwhile stays, as does a working
        // client until its replacement has handshaken.
        if !was_ready {
            return Ok(());
        }
        started.map_err(|error| {
            IpcError::new(
                &error.code,
                format!(
                    "{} (the agent that was already running stays in use)",
                    error.message
                ),
            )
        })?;
    }
    state.wsl.restart(distro, &old, client);
    if was_ready {
        state.revoke(distro)?;
    }
    Ok(())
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
fn detect(state: &AppState) -> Result<(Vec<Distribution>, u64), IpcError> {
    detect_within(state, DEFAULT_REQUEST_TIMEOUT)
}

/// `detect`, with the listing killed after `timeout`.
fn detect_within(
    state: &AppState,
    timeout: Duration,
) -> Result<(Vec<Distribution>, u64), IpcError> {
    let program = &state.wsl_program;
    let output = list_verbose(&program.program, &program.prefix, timeout)?;
    let printed = if output.stdout.is_empty() {
        &output.stderr
    } else {
        &output.stdout
    };
    // `wsl.exe` was found (a missing one failed above, as `wsl_unavailable`).
    let unreadable =
        |reason: String| IpcError::wsl_list_failed(format!("wsl.exe --list --verbose: {reason}"));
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
    let mut inner = state.environments.lock();
    inner.detected = Some(detected.clone());
    inner.generation += 1;
    Ok((detected, inner.generation))
}

/// A scan: forgets what earlier ones found, looks (`check_agents`) and answers
/// with the newest detection, which a probe's own listing may have refreshed.
fn scan(state: &AppState, detected: Vec<Distribution>, began: Instant) -> Vec<Distribution> {
    let scan = {
        let mut inner = state.environments.lock();
        inner.scan += 1;
        inner.probes.clear();
        inner.scan
    };
    check_agents(state, &detected, scan, began);
    let newest = state.environments.lock().detected.clone();
    newest.unwrap_or(detected)
}

/// Looks, read-only, for the installed agent in running distributions that
/// are enabled (to detect a same-version rebuild) or that this app has not
/// installed an agent in. A tool-owned, stopped or installing distribution
/// is not probed. `snapshot` can age, so each probe first checks that the
/// distribution is still running. Only `rescan_environments` calls this.
///
/// The whole rescan has `state.scan_budget`, counted from `began` (its start,
/// the initial listing included). When it is spent the rest is left
/// unchecked (reported "not checked") and this returns, also while a probe is
/// still running: that probe works on its own thread, ends by its own command
/// deadlines (which never exceed what was left of the budget when it began) and
/// its late result is dropped.
fn check_agents(state: &AppState, snapshot: &[Distribution], scan: u64, began: Instant) {
    let left = || state.scan_budget.saturating_sub(began.elapsed());
    for distro in snapshot {
        let name = &distro.name;
        if distro.state != DistributionState::Running
            || tool_owner(name).is_some()
            || state.environments.is_enabling(name)
            || (state.wsl.get(name).is_none()
                && state.environments.installed_version(name).is_some())
        {
            continue;
        }
        let remaining = left();
        if remaining.is_zero() {
            return;
        }
        let listing = remaining.min(DEFAULT_REQUEST_TIMEOUT);
        let Ok((fresh, generation)) = detect_within(state, listing) else {
            continue;
        };
        let remaining = left();
        if !is_running(&fresh, name) || state.environments.is_enabling(name) {
            continue;
        }
        if remaining.is_zero() {
            return;
        }
        let program = &state.wsl_program;
        let installer = Installer::via(&program.program, &program.prefix, name, AGENT_VERSION)
            .with_timeouts(
                remaining.min(DEFAULT_REQUEST_TIMEOUT),
                remaining.min(DEFAULT_REQUEST_TIMEOUT),
            );
        let bundle_path = state.agent_bundle.clone();
        let (done, result) = mpsc::channel();
        thread::spawn(move || {
            let probe = match installer.installed_agent() {
                Ok(Some((version, sha256))) => {
                    let rebuilt = version == AGENT_VERSION
                        && bundle_path
                            .and_then(|path| AgentBundle::open(path).ok())
                            .is_some_and(|bundle| bundle.sha256() != sha256);
                    Probe::Installed { version, rebuilt }
                }
                Ok(None) => Probe::NotInstalled,
                Err(_) => Probe::Failed,
            };
            let _ = done.send(probe);
        });
        let probe = match result.recv_timeout(remaining) {
            Ok(probe) => probe,
            // The budget ended with this probe still running.
            Err(_) => return,
        };
        let mut inner = state.environments.lock();
        // A newer detection may show a stopped distribution, or come from
        // an install that invalidates a same-version checksum discrepancy.
        let still_running = inner
            .detected
            .as_deref()
            .is_some_and(|newest| is_running(newest, name));
        let stale_rebuild = inner.generation != generation
            && matches!(probe, Probe::Installed { rebuilt: true, .. });
        if inner.scan == scan && still_running && !stale_rebuild {
            inner.probes.push((name.clone(), probe));
        }
    }
}

fn is_running(detected: &[Distribution], name: &str) -> bool {
    detected
        .iter()
        .any(|known| known.name == name && known.state == DistributionState::Running)
}

fn entries(
    state: &AppState,
    detected: &[Distribution],
    include_tool_owned: bool,
    wsl_problem: Option<WslProblemDto>,
) -> Vec<EnvironmentEntryDto> {
    let host = match state.host {
        Host::Windows => "Windows",
        Host::Linux => "Linux",
    };
    let listed = |name: &str| include_tool_owned || tool_owner(name).is_none();
    let mut hidden = 0;
    let mut rest = Vec::new();
    for distro in detected {
        if listed(&distro.name) {
            rest.push(entry(state, distro));
        } else {
            hidden += 1;
        }
    }
    // Enabled, yet no longer listed (unregistered meanwhile): keep it visible,
    // so that it can be disabled; a tool-owned one only on request, as above.
    for name in state.wsl.enabled() {
        if detected
            .iter()
            .any(|distro| distro.name.eq_ignore_ascii_case(&name))
        {
            continue;
        }
        if listed(&name) {
            rest.push(wsl_entry(
                state,
                &name,
                EnvironmentStateDto::Other,
                None,
                false,
            ));
        } else {
            hidden += 1;
        }
    }
    let mut entries = vec![EnvironmentEntryDto {
        name: host.into(),
        kind: EnvironmentKindDto::Native,
        state: EnvironmentStateDto::Running,
        wsl_version: None,
        is_default: false,
        enabled: true,
        agent: None,
        tool_owned: false,
        owner: None,
        git: None,
        agent_version: None,
        agent_update_available: None,
        hidden_tool_owned: Some(hidden),
        wsl_problem,
    }];
    entries.extend(rest);
    entries
}

fn entry(state: &AppState, distro: &Distribution) -> EnvironmentEntryDto {
    let environment_state = match distro.state {
        DistributionState::Running => EnvironmentStateDto::Running,
        DistributionState::Stopped => EnvironmentStateDto::Stopped,
        _ => EnvironmentStateDto::Other,
    };
    wsl_entry(
        state,
        &distro.name,
        environment_state,
        Some(distro.wsl_version),
        distro.is_default,
    )
}

fn wsl_entry(
    state: &AppState,
    name: &str,
    environment_state: EnvironmentStateDto,
    wsl_version: Option<u8>,
    is_default: bool,
) -> EnvironmentEntryDto {
    let facts = agent_facts(state, name);
    let owner = tool_owner(name);
    EnvironmentEntryDto {
        name: name.into(),
        kind: EnvironmentKindDto::Wsl,
        state: environment_state,
        wsl_version,
        is_default,
        enabled: state.wsl.get(name).is_some(),
        agent: Some(facts.status),
        tool_owned: owner.is_some(),
        owner: owner.map(str::to_owned),
        git: facts.git,
        agent_update_available: facts
            .version
            .as_deref()
            .map(|version| version != AGENT_VERSION || facts.update_pending),
        agent_version: facts.version,
        hidden_tool_owned: None,
        wsl_problem: None,
    }
}

/// A distribution that is not enabled: the version this app installed there
/// if it did, else what the read-only check found. With neither, the agent is
/// "not checked" (stopped, or the check failed), except a tool-owned
/// distribution, which never gets an agent and is never checked.
fn not_enabled_facts(state: &AppState, name: &str, installed: Option<String>) -> AgentFacts {
    let (status, version, rebuilt) = match (installed, state.environments.probe(name)) {
        (Some(version), _) => (AgentStatusDto::NotEnabled, Some(version), false),
        (None, Some(Probe::Installed { version, rebuilt })) => {
            (AgentStatusDto::NotEnabled, Some(version), rebuilt)
        }
        (None, Some(Probe::NotInstalled)) => (AgentStatusDto::NotEnabled, None, false),
        (None, Some(Probe::Failed)) => (AgentStatusDto::NotChecked, None, false),
        (None, None) if tool_owner(name).is_some() => (AgentStatusDto::NotEnabled, None, false),
        (None, None) => (AgentStatusDto::NotChecked, None, false),
    };
    AgentFacts {
        status,
        git: None,
        version,
        update_pending: rebuilt,
    }
}

/// What is known about a distribution's agent: its status, and, only when
/// known, its Git and installed version. Nothing is run or started to learn it.
struct AgentFacts {
    status: AgentStatusDto,
    /// What the ready agent reported in its `hello`.
    git: Option<GitDto>,
    version: Option<String>,
    /// The installed bytes differ from the bundle, or the running session
    /// has yet to switch to the new binary.
    update_pending: bool,
}

/// Waits for a request of that distribution's agent that is in flight (at most
/// its timeout), because the client answers one thing at a time.
///
/// The version is the one the ready agent reported, or else the one this app
/// last installed there; it is unknown when the agent has to be installed again.
fn agent_facts(state: &AppState, name: &str) -> AgentFacts {
    let installed = state.environments.installed_version(name);
    let without_agent = |status| AgentFacts {
        status,
        git: None,
        version: installed.clone(),
        update_pending: false,
    };
    if state.environments.is_enabling(name) {
        return without_agent(AgentStatusDto::Starting);
    }
    let Some(client) = state.wsl.get(name) else {
        return not_enabled_facts(state, name, installed);
    };
    // One snapshot: the Git, the version and the error of the same agent.
    let snapshot = client.snapshot();
    match snapshot.state {
        AgentState::Ready => AgentFacts {
            status: AgentStatusDto::Ready,
            git: snapshot.git,
            version: snapshot.agent_version.or(installed),
            update_pending: snapshot.needs_restart
                || matches!(
                    state.environments.probe(name),
                    Some(Probe::Installed { rebuilt: true, .. })
                ),
        },
        AgentState::Stopped => without_agent(AgentStatusDto::Starting),
        AgentState::Dead => match snapshot.last_error {
            // The agent has to be installed again.
            Some(error) if matches!(&*error.code, "agent_not_installed" | "protocol_mismatch") => {
                if &*error.code == "agent_not_installed" {
                    // Confirmed missing: what this app installed there is gone,
                    // also once the distribution is disabled.
                    state.environments.forget_install(name);
                }
                AgentFacts {
                    status: AgentStatusDto::InstallNeeded,
                    git: None,
                    version: None,
                    update_pending: false,
                }
            }
            Some(error) => without_agent(AgentStatusDto::Failed {
                code: error.code,
                message: error.message,
            }),
            None => without_agent(AgentStatusDto::Failed {
                code: "agent_failed".into(),
                message: "The EvolGit agent is not running".into(),
            }),
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The disabling lands right after the confirmation was consumed: there is
    /// no pending token left to kill, so the call itself must already be
    /// marked, or the enabling would go on and register a client. Consuming and
    /// marking are one step, so the disabling comes before it or after it.
    #[test]
    fn a_disabling_right_after_the_confirmation_was_consumed_cancels_the_call() {
        let environments = Environments::default();
        let token = environments
            .plan("Debian", false, Operation::Enable)
            .unwrap();
        let (enabling, _) = environments
            .claim("Debian", &token, Operation::Enable)
            .unwrap()
            .unwrap();
        environments.cancel_enabling("Debian");
        assert!(enabling.ensure_not_disabled(&environments.lock()).is_err());
    }

    #[test]
    fn a_disabling_before_the_claim_kills_the_token_and_one_after_does_not_give_it_back() {
        let environments = Environments::default();
        let token = environments
            .plan("Debian", false, Operation::Enable)
            .unwrap();
        environments.cancel_enabling("Debian");
        assert!(environments
            .claim("Debian", &token, Operation::Enable)
            .unwrap()
            .is_none());

        let token = environments
            .plan("Debian", false, Operation::Enable)
            .unwrap();
        let claimed = environments
            .claim("Debian", &token, Operation::Enable)
            .unwrap();
        environments.cancel_enabling("Debian");
        drop(claimed);
        assert!(environments
            .claim("Debian", &token, Operation::Enable)
            .unwrap()
            .is_none());
    }

    #[test]
    fn a_call_that_ends_before_installing_gives_the_token_back_unless_replaced() {
        let environments = Environments::default();
        let token = environments
            .plan("Debian", true, Operation::Enable)
            .unwrap();
        drop(
            environments
                .claim("Debian", &token, Operation::Enable)
                .unwrap(),
        );
        let (enabling, will_start) = environments
            .claim("Debian", &token, Operation::Enable)
            .unwrap()
            .unwrap();
        assert!(will_start);
        let newer = environments
            .plan("Debian", false, Operation::Enable)
            .unwrap();
        drop(enabling);
        assert!(environments
            .claim("Debian", &token, Operation::Enable)
            .unwrap()
            .is_none());
        assert!(environments
            .claim("Debian", &newer, Operation::Enable)
            .unwrap()
            .is_some());
    }
}

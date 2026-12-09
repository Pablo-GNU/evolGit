import type { IpcResult } from "../ipc/client";
import type { EnableEnvironmentDto, EnvironmentDto, EnvironmentEntryDto, InstallAgentDto, IpcError } from "../ipc/types";

export type EnablePlan = Extract<EnableEnvironmentDto, { outcome: "plan" }>;

// "Git: …" of a distribution, as the board words it minus the path (the agent does not report one). Absent when the
// IPC gave no Git: that means unknown, so no "Not found" is invented.
export function gitText(entry: EnvironmentEntryDto): string | undefined {
  if (!entry.git) return undefined;
  return `Found · ${entry.git.version.replace(/^git version /, "")}`;
}

// "Agent: …" of a distribution, as the board words it, from what the IPC reports. The host has no agent.
// "Not installed" only where the IPC says the agent is absent: a distribution that is not enabled and was looked at
// without finding a version, or one whose agent has to be installed again. `not_checked` is "Not checked".
export function agentText(entry: EnvironmentEntryDto, pending: boolean): string | undefined {
  const agent = entry.agent;
  if (!agent) return undefined;
  if (pending) return "Starting…";
  switch (agent.status) {
    case "starting": return "Starting…";
    case "failed": return `Failed · ${agent.message}`;
    case "install_needed": return "Not installed";
    case "not_checked": return "Not checked";
    case "ready":
    case "not_enabled": {
      if (entry.agentVersion === undefined) return agent.status === "ready" ? "Installed" : "Not installed";
      return entry.agentUpdateAvailable ? "Update available" : `Installed · ${entry.agentVersion}`;
    }
  }
}

export interface EnvironmentRow {
  name: string;
  stateIcon: string;
  stateText: string;
  version?: string;
  isDefault: boolean;
  suggested: boolean;
  // "Managed by <owner>" for a tool-owned distribution.
  owner?: string;
  agent: string;
  // The board's hint after "Not checked": only Rescan checks, and only a running distribution.
  agentHint?: string;
  git?: string;
  enabled: boolean;
  busy: boolean;
  switchDisabled: boolean;
  switchLabel: string;
  repair?: "Install agent" | "Reinstall agent";
  repairLabel?: string;
}

const notCheckedHint = " · Press Rescan while it is running to check it.";

const states = {
  running: { icon: "▶", text: "Running" },
  stopped: { icon: "■", text: "Stopped" },
  other: { icon: "◆", text: "Other state" },
} as const;

// The board shows Install agent where there is no agent and Reinstall agent where it failed or is out of date.
function repairFor(entry: EnvironmentEntryDto, agent: string): EnvironmentRow["repair"] {
  if (entry.toolOwned || agent === "Starting…") return undefined;
  if (agent === "Not installed") return "Install agent";
  return entry.agent?.status === "failed" || agent === "Update available" ? "Reinstall agent" : undefined;
}

// One row per WSL distribution; the host has no row. `pending` holds the distributions this window is enabling right now.
export function environmentRows(entries: readonly EnvironmentEntryDto[], pending: ReadonlySet<string>): EnvironmentRow[] {
  return entries.filter((entry) => entry.kind === "wsl").map((entry) => {
    const state = states[entry.state];
    const busy = pending.has(entry.name) || entry.agent?.status === "starting";
    // A distribution row without an agent status is unknown, never "Not installed".
    const agent = agentText(entry, pending.has(entry.name)) ?? "Not checked";
    const git = gitText(entry);
    const repair = repairFor(entry, agent);
    return {
      name: entry.name,
      stateIcon: state.icon,
      stateText: state.text,
      ...(entry.wslVersion !== undefined && { version: `WSL ${entry.wslVersion}` }),
      isDefault: entry.isDefault,
      suggested: entry.isDefault && !entry.enabled,
      ...(entry.toolOwned && entry.owner !== undefined && { owner: `Managed by ${entry.owner}` }),
      agent,
      ...(agent === "Not checked" && { agentHint: notCheckedHint }),
      ...(git !== undefined && { git }),
      enabled: entry.enabled,
      busy,
      switchDisabled: entry.toolOwned || busy,
      switchLabel: ` for ${entry.name}`,
      ...(repair && { repair, repairLabel: `${repair} (${entry.name})` }),
    };
  });
}

export interface HostInfo { name: string; linux: boolean; hidden: number; problem?: ListProblem }

// The host entry says which computer this is, how many tool-owned distributions the list left out and, on a Windows
// whose WSL could not be listed, why (the list itself is not an error then).
export function hostOf(entries: readonly EnvironmentEntryDto[]): HostInfo | undefined {
  const host = entries.find((entry) => entry.kind === "native");
  if (!host) return undefined;
  const problem = host.wslProblem && listProblem(host.wslProblem);
  return { name: host.name, linux: host.name === "Linux", hidden: host.hiddenToolOwned ?? 0, ...(problem && { problem }) };
}

// `found` counts every distribution detected, the hidden tool-owned ones included.
export function scanStatus(found: number, hidden: number, scanning: boolean): string {
  if (scanning) return "Rescanning WSL distributions…";
  return `Found ${found} ${found === 1 ? "distribution" : "distributions"}${hidden ? ` · ${hidden} hidden` : ""}`;
}

export type ConfirmPurpose =
  | { kind: "enable" }
  | { kind: "repair"; action: "Install agent" | "Reinstall agent" };

export interface PlanView { title: string; description: string; actionLabel: "Confirm" }

// The board's sentences ("will start <distro> if it is stopped …"), filled with what the plan says will happen: the
// start only when `willStart`, and the agent's version and path. Install/Reinstall agent installs without enabling.
export function planView(plan: EnablePlan, purpose: ConfirmPurpose): PlanView {
  const { distro } = plan;
  const home = `~ is your home folder in ${distro}`;
  const where = `version ${plan.agentVersion}, at ${plan.agentPath}`;
  const description = purpose.kind === "repair"
    ? `EvolGit will ${plan.willStart ? `start ${distro} if it is stopped and ` : ""}install its agent, ${where} (${home}).`
    : `EvolGit will install its agent in ${distro} if needed (${where}; ${home})${plan.willStart ? " and start the distribution if it is stopped" : ""}.`;
  return {
    title: purpose.kind === "repair" ? `${purpose.action} in ${distro}?` : `Use ${distro} with EvolGit?`,
    description,
    actionLabel: "Confirm",
  };
}

export interface EnableApi {
  enableEnvironment(name: string, confirmation?: string): Promise<IpcResult<EnableEnvironmentDto>>;
}

export interface InstallApi {
  installAgent(name: string, confirmation?: string): Promise<IpcResult<InstallAgentDto>>;
}

type Conversation<Done> = { kind: "done"; value: Done } | { kind: "cancelled" } | { kind: "failed"; error: IpcError };

// The two-step conversation both commands share (D5). The first call carries no token and only returns the plan;
// `ask` shows it and answers whether the user pressed Confirm. Only then is the plan's token sent. A plan that comes
// back from the confirmation is a new plan: it is shown again and never confirmed on the user's behalf.
async function converse<Done extends { outcome: string }>(
  call: (confirmation?: string) => Promise<IpcResult<EnablePlan | Done>>,
  ask: (plan: EnablePlan) => Promise<boolean>,
  onConfirmed: () => void,
): Promise<Conversation<Done>> {
  let answer = await call(undefined);
  for (;;) {
    if (!answer.ok) return { kind: "failed", error: answer.error };
    const { value } = answer;
    if (value.outcome !== "plan") return { kind: "done", value: value as Done };
    const plan = value as EnablePlan;
    if (!(await ask(plan))) return { kind: "cancelled" };
    onConfirmed();
    answer = await call(plan.confirmation);
  }
}

export type EnableOutcome =
  | { kind: "enabled"; environment: EnvironmentEntryDto }
  | { kind: "cancelled" }
  | { kind: "failed"; error: IpcError };

export async function runEnable(
  api: EnableApi,
  name: string,
  ask: (plan: EnablePlan) => Promise<boolean>,
  onConfirmed: () => void = () => {},
): Promise<EnableOutcome> {
  const done = await converse<Extract<EnableEnvironmentDto, { outcome: "enabled" }>>(
    (confirmation) => api.enableEnvironment(name, confirmation), ask, onConfirmed);
  return done.kind === "done" ? { kind: "enabled", environment: done.value.environment } : done;
}

export type InstallOutcome =
  | { kind: "installed"; environment: EnvironmentEntryDto }
  | { kind: "cancelled" }
  | { kind: "failed"; error: IpcError };

// Install/Reinstall agent: the same conversation over `install_agent`, which never enables the distribution.
export async function runInstall(
  api: InstallApi,
  name: string,
  ask: (plan: EnablePlan) => Promise<boolean>,
  onConfirmed: () => void = () => {},
): Promise<InstallOutcome> {
  const done = await converse<Extract<InstallAgentDto, { outcome: "installed" }>>(
    (confirmation) => api.installAgent(name, confirmation), ask, onConfirmed);
  return done.kind === "done" ? { kind: "installed", environment: done.value.environment } : done;
}

// What a failed WSL listing means for the Settings section: `wsl_unavailable` is the board's "WSL isn't installed on
// this PC"; `wsl_list_failed` is "WSL couldn't be listed" with the real message. Anything else is a generic error.
export type ListProblem = { kind: "missing" } | { kind: "failed"; detail: string };

export function listProblem(error: { code: string; message: string }): ListProblem | undefined {
  if (error.code === "wsl_unavailable") return { kind: "missing" };
  if (error.code === "wsl_list_failed") return { kind: "failed", detail: error.message };
  return undefined;
}

// Where a repository is served: the host (Windows, or Linux for a Linux path) or a WSL distribution.
// A Windows host never serves a bare `/…` path (D9), so a native path that starts with `/` but not `//` is Linux.
export function environmentLabel(environment: EnvironmentDto, rootDisplay: string): string {
  if (environment.kind === "wsl") return `WSL · ${environment.distro}`;
  return /^\/(?!\/)/.test(rootDisplay) ? "Linux" : "Windows";
}

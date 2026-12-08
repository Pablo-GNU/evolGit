import type { IpcResult } from "../ipc/client";
import type { EnableEnvironmentDto, EnvironmentDto, EnvironmentEntryDto, IpcError } from "../ipc/types";

export type EnablePlan = Extract<EnableEnvironmentDto, { outcome: "plan" }>;

// "Git: …" of a distribution, as the board words it minus the path (the agent does not report one). Absent when the
// IPC gave no Git: that means unknown, so no "Not found" is invented.
export function gitText(entry: EnvironmentEntryDto): string | undefined {
  if (!entry.git) return undefined;
  return `Found · ${entry.git.version.replace(/^git version /, "")}`;
}

// "Agent: …" of a distribution, as the board words it, from what the IPC reports. The host has no agent.
// A disabled distribution with no version known is "Not installed"; a ready agent always has its version.
export function agentText(entry: EnvironmentEntryDto, pending: boolean): string | undefined {
  const agent = entry.agent;
  if (!agent) return undefined;
  if (pending) return "Starting…";
  switch (agent.status) {
    case "starting": return "Starting…";
    case "failed": return `Failed · ${agent.message}`;
    case "install_needed": return "Not installed";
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
  git?: string;
  enabled: boolean;
  busy: boolean;
  switchDisabled: boolean;
  switchLabel: string;
  repair?: "Install agent" | "Reinstall agent";
  repairLabel?: string;
}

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
    const agent = agentText(entry, pending.has(entry.name)) ?? "Not installed";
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
      ...(git !== undefined && { git }),
      enabled: entry.enabled,
      busy,
      switchDisabled: entry.toolOwned || busy,
      switchLabel: ` for ${entry.name}`,
      ...(repair && { repair, repairLabel: `${repair} (${entry.name})` }),
    };
  });
}

export interface HostInfo { name: string; linux: boolean; hidden: number }

// The host entry says which computer this is and how many tool-owned distributions the list left out.
export function hostOf(entries: readonly EnvironmentEntryDto[]): HostInfo | undefined {
  const host = entries.find((entry) => entry.kind === "native");
  return host && { name: host.name, linux: host.name === "Linux", hidden: host.hiddenToolOwned ?? 0 };
}

// `found` counts every distribution detected, the hidden tool-owned ones included.
export function scanStatus(found: number, hidden: number, scanning: boolean): string {
  if (scanning) return "Rescanning WSL distributions…";
  return `Found ${found} ${found === 1 ? "distribution" : "distributions"}${hidden ? ` · ${hidden} hidden` : ""}`;
}

export type ConfirmPurpose =
  | { kind: "enable" }
  | { kind: "repair"; action: "Install agent" | "Reinstall agent"; enabled: boolean };

export interface PlanView { title: string; description: string; actionLabel: "Confirm" }

// Exactly what the plan says will happen, nothing the plan does not say. The IPC has no install-only call, so
// Install/Reinstall agent on a distribution that is off also turns it on, and the text says so.
export function planView(plan: EnablePlan, purpose: ConfirmPurpose): PlanView {
  const { distro } = plan;
  const install = `install its agent, version ${plan.agentVersion}, at ${plan.agentPath} (~ is your home folder in ${distro}).`;
  const start = plan.willStart
    ? `EvolGit will start ${distro}, which is stopped, and ${install}`
    : `${distro} is running, so EvolGit will not start it. EvolGit will ${install}`;
  const turnsOn = purpose.kind === "repair" && !purpose.enabled ? ` ${distro} will also be turned on for EvolGit.` : "";
  return {
    title: purpose.kind === "repair" ? `${purpose.action} in ${distro}?` : `Use ${distro} with EvolGit?`,
    description: start + turnsOn,
    actionLabel: "Confirm",
  };
}

export interface EnableApi {
  enableEnvironment(name: string, confirmation?: string): Promise<IpcResult<EnableEnvironmentDto>>;
}

export type EnableOutcome =
  | { kind: "enabled"; environment: EnvironmentEntryDto }
  | { kind: "cancelled" }
  | { kind: "failed"; error: IpcError };

// Two-step enabling (D5). The first call carries no token and only returns the plan; `ask` shows it and
// answers whether the user pressed Enable. Only then is the plan's token sent. A plan that comes back from
// the confirmation is a new plan: it is shown again and never confirmed on the user's behalf.
export async function runEnable(
  api: EnableApi,
  name: string,
  ask: (plan: EnablePlan) => Promise<boolean>,
  onConfirmed: () => void = () => {},
): Promise<EnableOutcome> {
  let answer = await api.enableEnvironment(name, undefined);
  for (;;) {
    if (!answer.ok) return { kind: "failed", error: answer.error };
    if (answer.value.outcome === "enabled") return { kind: "enabled", environment: answer.value.environment };
    const plan = answer.value;
    if (!(await ask(plan))) return { kind: "cancelled" };
    onConfirmed();
    answer = await api.enableEnvironment(name, plan.confirmation);
  }
}

// Where a repository is served: the host (Windows, or Linux for a Linux path) or a WSL distribution.
// A Windows host never serves a bare `/…` path (D9), so a native path that starts with `/` but not `//` is Linux.
export function environmentLabel(environment: EnvironmentDto, rootDisplay: string): string {
  if (environment.kind === "wsl") return `WSL · ${environment.distro}`;
  return /^\/(?!\/)/.test(rootDisplay) ? "Linux" : "Windows";
}

import type { IpcResult } from "../ipc/client";
import type { EnableEnvironmentDto, EnvironmentDto, EnvironmentEntryDto, IpcError } from "../ipc/types";

export type EnablePlan = Extract<EnableEnvironmentDto, { outcome: "plan" }>;

// The agent line of a distribution, as words (never colour alone). The host has no agent.
export function agentStatusText(entry: EnvironmentEntryDto): string | undefined {
  const agent = entry.agent;
  if (!agent) return undefined;
  switch (agent.status) {
    case "not_enabled": return "Not enabled";
    case "install_needed": return "Install needed";
    case "starting": return "Starting…";
    case "ready": return "Ready";
    case "failed": return `Failed · ${agent.code}: ${agent.message}`;
  }
}

export interface EnvironmentRow {
  name: string;
  host: boolean;
  stateIcon: string;
  stateText: string;
  version?: string;
  isDefault: boolean;
  suggested: boolean;
  agent?: string;
  enabled: boolean;
  busy: boolean;
  switchDisabled: boolean;
  switchLabel: string;
  repair?: "Install agent" | "Reinstall agent";
  note?: string;
}

const states = {
  running: { icon: "▶", text: "Running" },
  stopped: { icon: "■", text: "Stopped" },
  other: { icon: "◆", text: "Other state" },
} as const;

// `pending` holds the distributions this window is enabling right now.
export function environmentRows(entries: readonly EnvironmentEntryDto[], pending: ReadonlySet<string>): EnvironmentRow[] {
  return entries.map((entry) => {
    const host = entry.kind === "native";
    const state = states[entry.state];
    const status = entry.agent?.status;
    const busy = !host && (pending.has(entry.name) || status === "starting");
    const agent = pending.has(entry.name) ? "Starting…" : agentStatusText(entry);
    return {
      name: entry.name,
      host,
      stateIcon: state.icon,
      stateText: state.text,
      ...(entry.wslVersion !== undefined && { version: `WSL ${entry.wslVersion}` }),
      isDefault: entry.isDefault,
      suggested: !host && entry.isDefault && !entry.enabled,
      ...(agent !== undefined && { agent }),
      enabled: entry.enabled,
      busy,
      switchDisabled: host || busy,
      switchLabel: ` for ${entry.name}`,
      ...(!busy && status === "install_needed" && { repair: "Install agent" as const }),
      ...(!busy && status === "failed" && { repair: "Reinstall agent" as const }),
      ...(host && { note: "Always available" }),
    };
  });
}

export function scanStatus(count: number, scanning: boolean): string {
  if (scanning) return "Rescanning WSL distributions…";
  if (count === 0) return "No distributions found";
  return `Found ${count} ${count === 1 ? "distribution" : "distributions"}`;
}

export interface PlanView { title: string; lines: string[]; actionLabel: "Enable" }

// Exactly what the plan says will happen, nothing the plan does not say.
export function planView(plan: EnablePlan): PlanView {
  const { distro } = plan;
  return {
    title: `Use ${distro} with EvolGit?`,
    lines: [
      plan.willStart ? `${distro} is stopped. EvolGit will start it.` : `${distro} is running. EvolGit will not start it.`,
      `EvolGit will install its agent, version ${plan.agentVersion}, at ${plan.agentPath} (~ is your home folder in ${distro}).`,
      "Turning the distribution off later leaves the agent installed.",
    ],
    actionLabel: "Enable",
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

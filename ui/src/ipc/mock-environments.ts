// Headless mock of the environment commands (build:mock / dev:mock only). `?host=linux` selects the Linux host,
// `?host=nowsl` a Windows without WSL (the host entry carries a wsl_unavailable problem), `?host=listfailed` a Windows
// whose WSL exists but cannot be listed (the host entry carries a wsl_list_failed problem with its real message; enabling
// and installing still fail with it), `?host=nodistros` a Windows with WSL
// and no distribution.
// The distributions cover every agent status and both plans; Fedora's confirmation answers a fresh plan once.
// Like the backend, listing never checks an agent: a running distribution that is not enabled reads `not_checked`
// until a rescan looks at it, and a stopped one is never looked at.
import { parseEnableEnvironmentDto, parseEnvironmentEntryDto, parseInstallAgentDto, parseIpcError } from "./guards";
import type { IpcClient, IpcResult } from "./client";
import type { AgentStatusDto, EnvironmentEntryDto, GitDto, IpcError } from "./types";

// `knownGit` is what the simulated agent would report once ready; it is not part of the emitted row (see `entry`).
type Distro = Omit<EnvironmentEntryDto, "kind" | "agent" | "toolOwned" | "git"> & { agent: AgentStatusDto; toolOwned?: boolean; knownGit?: GitDto };
type Methods = Pick<IpcClient, "listEnvironments" | "rescanEnvironments" | "enableEnvironment" | "installAgent" | "disableEnvironment">;
export interface MockEnvironments extends Methods { isEnabled(name: string): boolean }

// The version the mock app bundles (the plan's agentVersion).
const bundled = "0.1.0";
// The tool-owned names of the backend (`evolgit_core::wsl::tool_owner`), matched ignoring case.
const toolOwners: readonly (readonly [string, string])[] = [
  ["docker-desktop", "Docker Desktop"], ["docker-desktop-data", "Docker Desktop"],
  ["rancher-desktop", "Rancher Desktop"], ["rancher-desktop-data", "Rancher Desktop"],
];
const toolOwner = (name: string) => toolOwners.find(([owned]) => owned === name.toLowerCase())?.[1];
const git = (version: string): GitDto => ({ version: `git version ${version}`, supportsPathFormatAbsolute: true, supportsWorktreeListZ: true });

const distro = (name: string, state: Distro["state"], wslVersion: number, agent: AgentStatusDto, enabled: boolean, extra: Partial<Distro> = {}): Distro =>
  ({ name, state, wslVersion, agent, enabled, isDefault: false, ...extra });

const initial = (): Distro[] => [
  distro("Debian", "running", 2, { status: "ready" }, true,
    { isDefault: true, knownGit: git("2.47.3"), agentVersion: bundled, agentUpdateAvailable: false }),
  // Disabled, with the agent this app installed earlier (older than the bundled one); its Git is only known once ready.
  distro("Ubuntu-24.04", "stopped", 2, { status: "not_enabled" }, false,
    { agentVersion: "0.0.9", agentUpdateAvailable: true, knownGit: git("2.43.0") }),
  // Running and never looked at: a rescan finds no agent (not installed).
  distro("Fedora", "running", 2, { status: "not_checked" }, false),
  // Enabled, so the backend reports it running; its agent has to be installed again.
  distro("kali-linux", "running", 1, { status: "install_needed" }, true),
  // Stopped, nothing known about its agent: looking would start it.
  distro("Gentoo", "stopped", 2, { status: "not_checked" }, false),
  distro("Alpine", "running", 2, { status: "starting" }, false),
  distro("Arch", "other", 2, { status: "failed", code: "agent_failed", message: "The EvolGit agent did not answer within 30s" }, true),
  distro("docker-desktop", "running", 2, { status: "not_enabled" }, false, { toolOwned: true, owner: "Docker Desktop" }),
];

const ok = <T>(value: T): IpcResult<T> => ({ ok: true, value });
const fail = <T>(error: IpcError): IpcResult<T> => ({ ok: false, error });
const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export type MockHost = "windows" | "linux" | "nowsl" | "listfailed" | "nodistros";

const unavailable = "WSL launcher was not found: wsl.exe";
const listFailed = "wsl.exe --list --verbose: failed: Catastrophic failure\nError code: Wsl/Service/E_UNEXPECTED";

export function createMockEnvironments(host: MockHost, timing = { delayMs: 50, enableMs: 1500 }): MockEnvironments {
  const distros = host === "nodistros" ? [] : initial();
  // One pending token per distribution, bound to its operation, like the backend: a plan of the other operation
  // replaces it, so an earlier token of either kind answers a plan again.
  const tokens = new Map<string, { operation: "enable" | "install"; confirmation: string }>();
  const enabling = new Set<string>();
  let counter = 0;
  let fedoraStopped = false;
  // A Windows whose WSL cannot be listed still lists itself, with the reason on its entry, as the backend does.
  const wslProblem = host === "nowsl" ? { code: "wsl_unavailable", message: unavailable }
    : host === "listfailed" ? { code: "wsl_list_failed", message: listFailed } : undefined;
  const hostEntry = (hiddenToolOwned: number): EnvironmentEntryDto => parseEnvironmentEntryDto(
    { name: host === "linux" ? "Linux" : "Windows", kind: "native", state: "running", isDefault: false, enabled: true, toolOwned: false, hiddenToolOwned,
      ...(wslProblem && { wslProblem }) });
  // The Git and the installed version follow the effective agent status of the emitted row, as the backend does:
  // Git only while that agent is ready, the version never while an install is needed.
  const entry = (item: Distro): EnvironmentEntryDto => {
    const { toolOwned = false, knownGit, agentVersion, agentUpdateAvailable, ...rest } = item;
    const agent: AgentStatusDto = enabling.has(item.name) ? { status: "starting" } : item.agent;
    return parseEnvironmentEntryDto({
      ...rest, toolOwned, kind: "wsl", agent,
      ...(agent.status === "ready" && knownGit && { git: knownGit }),
      ...(agent.status !== "install_needed" && agentVersion !== undefined && { agentVersion, agentUpdateAvailable }),
    });
  };
  const entries = (includeToolOwned: boolean) => {
    if (host === "linux" || wslProblem) return [hostEntry(0)];
    const shown = distros.filter((item) => includeToolOwned || !item.toolOwned);
    return [hostEntry(distros.length - shown.length), ...shown.map(entry)];
  };
  const planFor = (item: Distro, operation: "enable" | "install"): { outcome: "plan" } & Record<string, unknown> => {
    const confirmation = `mock-token-${++counter}`;
    tokens.set(item.name, { operation, confirmation });
    return {
      outcome: "plan", distro: item.name, willStart: item.state === "stopped", agentVersion: "0.1.0",
      agentPath: "~/.local/share/evolgit/agent/0.1.0/evolgit-agent", confirmation,
    };
  };
  // What both commands check before anything else, in the backend's order; the item when they pass.
  const confirms = (name: string, operation: "enable" | "install", confirmation: string | undefined) => {
    const pending = tokens.get(name);
    return confirmation !== undefined && pending?.operation === operation && pending.confirmation === confirmation;
  };
  const resolve = (name: string): IpcResult<Distro> => {
    if (host === "linux") return fail(error("wsl_unavailable", "WSL is not used on Linux"));
    // Decided by the name alone, like the backend: before any listing or lookup, with or without a token.
    const owner = toolOwner(name);
    if (owner) return fail(error("tool_owned_distribution", `${name} is managed by ${owner} and cannot be used with EvolGit`));
    if (host === "nowsl") return fail(error("wsl_unavailable", unavailable));
    if (host === "listfailed") return fail(error("wsl_list_failed", listFailed));
    const item = distros.find((candidate) => candidate.name === name);
    return item ? ok(item) : fail(error("distro_not_found", "There is no distribution with the supplied name."));
  };
  const error = (code: IpcError["code"], message: string) => parseIpcError({ code, message });

  return {
    isEnabled: (name) => distros.some((item) => item.name === name && item.enabled),
    async listEnvironments(includeToolOwned) {
      await wait(timing.delayMs);
      return ok(entries(includeToolOwned));
    },
    async rescanEnvironments(includeToolOwned) {
      await wait(timing.delayMs * 4);
      // The only action that checks agents: a running distribution that is not enabled gets looked at (nothing found
      // here means not installed); a stopped one is never touched, because looking would start it.
      for (const item of distros) {
        if (item.state === "running" && !item.enabled && !item.toolOwned && item.agent.status === "not_checked") {
          item.agent = { status: "not_enabled" };
        }
      }
      return ok(entries(includeToolOwned));
    },
    async enableEnvironment(name, confirmation) {
      await wait(timing.delayMs);
      const found = resolve(name);
      if (!found.ok) return found;
      const item = found.value;
      if (!confirms(name, "enable", confirmation)) return ok(parseEnableEnvironmentDto(planFor(item, "enable")));
      tokens.delete(name);
      if (name === "Fedora" && !fedoraStopped) {
        // It stopped between the plan and the confirmation, so the start was not disclosed: plan again.
        fedoraStopped = true;
        item.state = "stopped";
        return ok(parseEnableEnvironmentDto(planFor(item, "enable")));
      }
      enabling.add(name);
      await wait(timing.enableMs);
      enabling.delete(name);
      if (name === "Arch") return fail(error("agent_failed", "The EvolGit agent did not answer within 30s"));
      Object.assign(item, { state: "running", enabled: true, agent: { status: "ready" }, agentVersion: bundled, agentUpdateAvailable: false });
      return ok(parseEnableEnvironmentDto({ outcome: "enabled", environment: entry(item) }));
    },
    async installAgent(name, confirmation) {
      await wait(timing.delayMs);
      const found = resolve(name);
      if (!found.ok) return found;
      const item = found.value;
      if (!confirms(name, "install", confirmation)) return ok(parseInstallAgentDto(planFor(item, "install")));
      tokens.delete(name);
      enabling.add(name);
      await wait(timing.enableMs);
      enabling.delete(name);
      if (name === "Arch") return fail(error("agent_failed", "The EvolGit agent did not answer within 30s"));
      // Installed, never enabled: one that was off stays off. An enabled one whose agent was missing gets its client
      // restarted, so it is ready; a healthy one keeps its status.
      const unknown = item.agent.status === "not_checked";
      const restarted = item.enabled && item.agent.status === "install_needed";
      Object.assign(item, {
        state: "running", agentVersion: bundled, agentUpdateAvailable: false,
        ...(unknown && { agent: { status: "not_enabled" } }), ...(restarted && { agent: { status: "ready" } }),
      });
      return ok(parseInstallAgentDto({ outcome: "installed", environment: entry(item) }));
    },
    async disableEnvironment(name) {
      await wait(timing.delayMs);
      const item = distros.find((candidate) => candidate.name === name);
      if (item) {
        Object.assign(item, { enabled: false, agent: { status: "not_enabled" } });
      }
      return ok(undefined);
    },
  };
}

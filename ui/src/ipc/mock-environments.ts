// Headless mock of the environment commands (build:mock / dev:mock only). `?host=linux` selects the Linux host,
// `?host=nowsl` a Windows without WSL (the listing answers wsl_unavailable).
// The distributions cover every agent status and both plans; Fedora's confirmation answers a fresh plan once.
import { parseEnableEnvironmentDto, parseEnvironmentEntryDto, parseIpcError } from "./guards";
import type { IpcClient, IpcResult } from "./client";
import type { AgentStatusDto, EnableEnvironmentDto, EnvironmentEntryDto, IpcError } from "./types";

type Distro = Omit<EnvironmentEntryDto, "kind" | "agent"> & { agent: AgentStatusDto; toolOwned?: boolean };
type Methods = Pick<IpcClient, "listEnvironments" | "rescanEnvironments" | "enableEnvironment" | "disableEnvironment">;
export interface MockEnvironments extends Methods { isEnabled(name: string): boolean }

const distro = (name: string, state: Distro["state"], wslVersion: number, agent: AgentStatusDto, enabled: boolean, extra: Partial<Distro> = {}): Distro =>
  ({ name, state, wslVersion, agent, enabled, isDefault: false, ...extra });

const initial = (): Distro[] => [
  distro("Debian", "running", 2, { status: "ready" }, true, { isDefault: true }),
  distro("Ubuntu-24.04", "stopped", 2, { status: "not_enabled" }, false),
  distro("Fedora", "running", 2, { status: "not_enabled" }, false),
  distro("kali-linux", "stopped", 1, { status: "install_needed" }, true),
  distro("Alpine", "running", 2, { status: "starting" }, false),
  distro("Arch", "other", 2, { status: "failed", code: "agent_failed", message: "The EvolGit agent did not answer within 30s" }, true),
  distro("docker-desktop", "running", 2, { status: "not_enabled" }, false, { toolOwned: true }),
];

const ok = <T>(value: T): IpcResult<T> => ({ ok: true, value });
const fail = <T>(error: IpcError): IpcResult<T> => ({ ok: false, error });
const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export function createMockEnvironments(host: "windows" | "linux" | "nowsl", timing = { delayMs: 50, enableMs: 1500 }): MockEnvironments {
  const distros = initial();
  const tokens = new Map<string, string>();
  const enabling = new Set<string>();
  let counter = 0;
  let fedoraStopped = false;
  const hostEntry = (): EnvironmentEntryDto => parseEnvironmentEntryDto(
    { name: host === "linux" ? "Linux" : "Windows", kind: "native", state: "running", isDefault: false, enabled: true });
  const entry = (item: Distro): EnvironmentEntryDto => {
    const { toolOwned: _toolOwned, ...rest } = item;
    return parseEnvironmentEntryDto({ ...rest, kind: "wsl", agent: enabling.has(item.name) ? { status: "starting" } : item.agent });
  };
  const entries = (includeToolOwned: boolean) => host === "linux" ? [hostEntry()]
    : [hostEntry(), ...distros.filter((item) => includeToolOwned || !item.toolOwned).map(entry)];
  const planFor = (item: Distro): IpcResult<EnableEnvironmentDto> => {
    const confirmation = `mock-token-${++counter}`;
    tokens.set(item.name, confirmation);
    return ok(parseEnableEnvironmentDto({
      outcome: "plan", distro: item.name, willStart: item.state === "stopped", agentVersion: "0.1.0",
      agentPath: "~/.local/share/evolgit/agent/0.1.0/evolgit-agent", confirmation,
    }));
  };
  const error = (code: IpcError["code"], message: string) => parseIpcError({ code, message });

  return {
    isEnabled: (name) => distros.some((item) => item.name === name && item.enabled),
    async listEnvironments(includeToolOwned) {
      await wait(timing.delayMs);
      if (host === "nowsl") return fail(error("wsl_unavailable", "WSL launcher was not found: wsl.exe"));
      return ok(entries(includeToolOwned));
    },
    async rescanEnvironments(includeToolOwned) {
      await wait(timing.delayMs * 4);
      if (host === "nowsl") return fail(error("wsl_unavailable", "WSL launcher was not found: wsl.exe"));
      return ok(entries(includeToolOwned));
    },
    async enableEnvironment(name, confirmation) {
      await wait(timing.delayMs);
      if (host !== "windows") return fail(error("wsl_unavailable", host === "linux" ? "WSL is not used on Linux" : "WSL launcher was not found: wsl.exe"));
      const item = distros.find((candidate) => candidate.name === name);
      if (!item) return fail(error("distro_not_found", "There is no distribution with the supplied name."));
      if (confirmation === undefined || tokens.get(name) !== confirmation) return planFor(item);
      tokens.delete(name);
      if (name === "Fedora" && !fedoraStopped) {
        // It stopped between the plan and the confirmation, so the start was not disclosed: plan again.
        fedoraStopped = true;
        item.state = "stopped";
        return planFor(item);
      }
      enabling.add(name);
      await wait(timing.enableMs);
      enabling.delete(name);
      if (name === "Arch") return fail(error("agent_failed", "The EvolGit agent did not answer within 30s"));
      Object.assign(item, { state: "running", enabled: true, agent: { status: "ready" } });
      return ok(parseEnableEnvironmentDto({ outcome: "enabled", environment: entry(item) }));
    },
    async disableEnvironment(name) {
      await wait(timing.delayMs);
      const item = distros.find((candidate) => candidate.name === name);
      if (item) Object.assign(item, { enabled: false, agent: { status: "not_enabled" } });
      return ok(undefined);
    },
  };
}

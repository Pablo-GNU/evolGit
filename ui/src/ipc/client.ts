import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  parseEnableEnvironmentDto, parseEnvironmentEntryDto, parseInstallAgentDto, parseIpcError, parseRepositoryDto, parseWorktreeDto,
  parseWorktreeStatusDto,
} from "./guards";
import type {
  EnableEnvironmentDto, EnvironmentEntryDto, InstallAgentDto, IpcError, RepositoryDto, WorktreeDto, WorktreeStatusDto,
} from "./types";

// Command failures are data, not rejected promises. The picker returns null on
// cancellation and rejects with IpcError on failure to keep its nullable API.
export type IpcResult<T> = { ok: true; value: T } | { ok: false; error: IpcError };

export interface IpcClient {
  openRepository(path: string): Promise<IpcResult<RepositoryDto>>;
  listWorktrees(repositoryId: string): Promise<IpcResult<WorktreeDto[]>>;
  worktreeStatus(repositoryId: string, worktreePathRaw: string): Promise<IpcResult<WorktreeStatusDto>>;
  closeRepository(repositoryId: string): Promise<IpcResult<void>>;
  listEnvironments(includeToolOwned: boolean): Promise<IpcResult<EnvironmentEntryDto[]>>;
  rescanEnvironments(includeToolOwned: boolean): Promise<IpcResult<EnvironmentEntryDto[]>>;
  // Without a confirmation the answer is a plan and nothing was done; the plan's token confirms it.
  enableEnvironment(name: string, confirmation?: string): Promise<IpcResult<EnableEnvironmentDto>>;
  // Installs or reinstalls the agent WITHOUT enabling the distribution. Same two steps as enableEnvironment, with
  // its own confirmations.
  installAgent(name: string, confirmation?: string): Promise<IpcResult<InstallAgentDto>>;
  disableEnvironment(name: string): Promise<IpcResult<void>>;
  pickFolder(): Promise<string | null>;
}

function ipcError(error: unknown): IpcError {
  try {
    return parseIpcError(error);
  } catch {
    return { code: "internal_error", message: "Unexpected IPC failure" };
  }
}

async function command<T>(
  name: string,
  args: Record<string, string | boolean>,
  parse: (value: unknown) => T,
): Promise<IpcResult<T>> {
  try {
    return { ok: true, value: parse(await invoke<unknown>(name, args)) };
  } catch (error) {
    return { ok: false, error: ipcError(error) };
  }
}

const parseEntries = (value: unknown): EnvironmentEntryDto[] => {
  if (!Array.isArray(value)) throw new TypeError("Invalid IPC environment list");
  return Array.from(value, parseEnvironmentEntryDto);
};
const parseAcknowledgement = (value: unknown): void => {
  if (value !== null) throw new TypeError("Invalid IPC acknowledgement");
};

export const tauriIpcClient: IpcClient = {
  openRepository: (path) => command("open_repository", { path }, parseRepositoryDto),
  listWorktrees: (repositoryId) => command("list_worktrees", { repositoryId }, (value) => {
    if (!Array.isArray(value)) throw new TypeError("Invalid IPC worktree list");
    return Array.from(value, parseWorktreeDto);
  }),
  worktreeStatus: (repositoryId, worktreePathRaw) =>
    command("worktree_status", { repositoryId, worktreePathRaw }, parseWorktreeStatusDto),
  closeRepository: (repositoryId) => command("close_repository", { repositoryId }, (value) => {
    if (value !== null) throw new TypeError("Invalid IPC close acknowledgement");
  }),
  listEnvironments: (includeToolOwned) => command("list_environments", { includeToolOwned }, parseEntries),
  rescanEnvironments: (includeToolOwned) => command("rescan_environments", { includeToolOwned }, parseEntries),
  enableEnvironment: (name, confirmation) => command(
    "enable_environment", confirmation === undefined ? { name } : { name, confirmation }, parseEnableEnvironmentDto),
  installAgent: (name, confirmation) => command(
    "install_agent", confirmation === undefined ? { name } : { name, confirmation }, parseInstallAgentDto),
  disableEnvironment: (name) => command("disable_environment", { name }, parseAcknowledgement),
  async pickFolder() {
    try {
      const path: unknown = await open({ directory: true, multiple: false });
      if (path === null || typeof path === "string") return path;
      throw new TypeError("Invalid folder picker result");
    } catch (error) {
      throw ipcError(error);
    }
  },
};

import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { parseIpcError, parseRepositoryDto, parseWorktreeDto, parseWorktreeStatusDto } from "./guards";
import type { IpcError, RepositoryDto, WorktreeDto, WorktreeStatusDto } from "./types";

// Command failures are data, not rejected promises. The picker returns null on
// cancellation and rejects with IpcError on failure to keep its nullable API.
export type IpcResult<T> = { ok: true; value: T } | { ok: false; error: IpcError };

export interface IpcClient {
  openRepository(path: string): Promise<IpcResult<RepositoryDto>>;
  listWorktrees(repositoryId: string): Promise<IpcResult<WorktreeDto[]>>;
  worktreeStatus(repositoryId: string, worktreePathRaw: string): Promise<IpcResult<WorktreeStatusDto>>;
  closeRepository(repositoryId: string): Promise<IpcResult<void>>;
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
  args: Record<string, string>,
  parse: (value: unknown) => T,
): Promise<IpcResult<T>> {
  try {
    return { ok: true, value: parse(await invoke<unknown>(name, args)) };
  } catch (error) {
    return { ok: false, error: ipcError(error) };
  }
}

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

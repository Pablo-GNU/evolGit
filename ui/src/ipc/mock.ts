import type { IpcClient } from "./client";

async function notImplemented(): Promise<never> {
  throw new Error("Mock IPC is not implemented");
}

export const mockIpcClient: IpcClient = {
  openRepository: notImplemented,
  listWorktrees: notImplemented,
  worktreeStatus: notImplemented,
  closeRepository: notImplemented,
  pickFolder: notImplemented,
};

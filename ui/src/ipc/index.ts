import { tauriIpcClient } from "./client";
import { mockIpcClient } from "./mock";

export const ipc = import.meta.env.VITE_IPC === "mock" ? mockIpcClient : tauriIpcClient;
export type { IpcClient, IpcResult } from "./client";

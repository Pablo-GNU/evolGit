import { Channel, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  parseCommitContextDto, parseCommitEventDto, parseCommitPreviewDto, parseCommitStartedDto, parseEnableEnvironmentDto, parseEnvironmentEntryDto, parseInstallAgentDto, parseIpcError, parseLocationCheckDto, parseOpenRepositoryDto, parseRecentRepositoryList, parseWorktreeDto,
  parseWorktreeStatusDto,
} from "./guards";
import type {
  CommitContextDto, CommitEventDto, CommitPlanDto, CommitPreviewDto, CommitStartedDto, EnableEnvironmentDto, EnvironmentEntryDto, InstallAgentDto, IpcError, LocationCheckDto, OpenRepositoryDto, RecentRepositoryDto, WorktreeDto, WorktreeStatusDto,
} from "./types";

// Command failures are data, not rejected promises. The picker returns null on
// cancellation and rejects with IpcError on failure to keep its nullable API.
export type IpcResult<T> = { ok: true; value: T } | { ok: false; error: IpcError };

export interface IpcClient {
  // One repository is one handle (D2): the answer says whether this call registered it, or whether it is the
  // tab that already has it, whose `id` Open switches to.
  openRepository(path: string): Promise<IpcResult<OpenRepositoryDto>>;
  // The read-only check Open runs before it opens anything: one state for an environment and a path, and no
  // registered repository, so typing a path never changes what is open.
  checkLocation(path: string): Promise<IpcResult<LocationCheckDto>>;
  listWorktrees(repositoryId: string): Promise<IpcResult<WorktreeDto[]>>;
  worktreeStatus(repositoryId: string, worktreePathRaw: string): Promise<IpcResult<WorktreeStatusDto>>;
  closeRepository(repositoryId: string): Promise<IpcResult<void>>;
  // The Recent list of app data: at most ten entries, most recent first. A missing, unreadable or corrupt file is an
  // empty list, never an error; `open_repository` records the repository once it is open.
  recentRepositories(): Promise<IpcResult<RecentRepositoryDto[]>>;
  listEnvironments(includeToolOwned: boolean): Promise<IpcResult<EnvironmentEntryDto[]>>;
  rescanEnvironments(includeToolOwned: boolean): Promise<IpcResult<EnvironmentEntryDto[]>>;
  // Without a confirmation the answer is a plan and nothing was done; the plan's token confirms it.
  enableEnvironment(name: string, confirmation?: string): Promise<IpcResult<EnableEnvironmentDto>>;
  // Installs or reinstalls the agent WITHOUT enabling the distribution. Same two steps as enableEnvironment, with
  // its own confirmations.
  installAgent(name: string, confirmation?: string): Promise<IpcResult<InstallAgentDto>>;
  disableEnvironment(name: string): Promise<IpcResult<void>>;
  // Commit editor: native repositories and those of an enabled WSL distribution (through its agent); a WSL path of a
  // distribution that is not enabled answers wsl_commit_unavailable.
  // Reads what the editor shows and issues the snapshot token that commit sends back.
  commitContext(repositoryId: string, worktreePathRaw: string): Promise<IpcResult<CommitContextDto>>;
  // The command and final message the plan would use, for display only; nothing runs.
  commitPreview(repositoryId: string, worktreePathRaw: string, plan: CommitPlanDto): Promise<IpcResult<CommitPreviewDto>>;
  // Answers at once with the operation id once the plan and token pass. Hook output and the result then
  // arrive at `onEvent` in order, the "finished" event last; refusals found while writing (identity_unset,
  // index_locked, stale_snapshot) are that event's `error` result.
  commit(
    repositoryId: string, worktreePathRaw: string, plan: CommitPlanDto, snapshotToken: string,
    onEvent: (event: CommitEventDto) => void,
  ): Promise<IpcResult<CommitStartedDto>>;
  // Asks the running commit to stop; what happened to HEAD arrives as its final event.
  cancelCommit(operationId: string): Promise<IpcResult<void>>;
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
  args: Record<string, unknown>,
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

// An event that does not parse becomes an internal_error final: an unreadable "finished" would otherwise
// leave the commit dialog waiting forever. A later real "finished" is the caller's to ignore.
const unreadableEvent: CommitEventDto = {
  event: "finished",
  result: { outcome: "error", code: "internal_error", message: "Unexpected IPC event" },
};

export const tauriIpcClient: IpcClient = {
  openRepository: (path) => command("open_repository", { path }, parseOpenRepositoryDto),
  checkLocation: (path) => command("check_location", { path }, parseLocationCheckDto),
  listWorktrees: (repositoryId) => command("list_worktrees", { repositoryId }, (value) => {
    if (!Array.isArray(value)) throw new TypeError("Invalid IPC worktree list");
    return Array.from(value, parseWorktreeDto);
  }),
  worktreeStatus: (repositoryId, worktreePathRaw) =>
    command("worktree_status", { repositoryId, worktreePathRaw }, parseWorktreeStatusDto),
  closeRepository: (repositoryId) => command("close_repository", { repositoryId }, (value) => {
    if (value !== null) throw new TypeError("Invalid IPC close acknowledgement");
  }),
  recentRepositories: () => command("recent_repositories", {}, parseRecentRepositoryList),
  listEnvironments: (includeToolOwned) => command("list_environments", { includeToolOwned }, parseEntries),
  rescanEnvironments: (includeToolOwned) => command("rescan_environments", { includeToolOwned }, parseEntries),
  enableEnvironment: (name, confirmation) => command(
    "enable_environment", confirmation === undefined ? { name } : { name, confirmation }, parseEnableEnvironmentDto),
  installAgent: (name, confirmation) => command(
    "install_agent", confirmation === undefined ? { name } : { name, confirmation }, parseInstallAgentDto),
  disableEnvironment: (name) => command("disable_environment", { name }, parseAcknowledgement),
  commitContext: (repositoryId, worktreePathRaw) =>
    command("commit_context", { repositoryId, worktreePathRaw }, parseCommitContextDto),
  commitPreview: (repositoryId, worktreePathRaw, plan) =>
    command("commit_preview", { repositoryId, worktreePathRaw, plan }, parseCommitPreviewDto),
  commit(repositoryId, worktreePathRaw, plan, snapshotToken, onEvent) {
    // Only decoding is guarded: an exception of the caller's callback is the caller's and passes through.
    // At most one terminal event reaches the caller, and none before the caller has the answer with the
    // operation id (a refusal found at once can reach the channel ahead of it): events are held until the
    // caller's continuation has run, then delivered in order.
    const channel = new Channel<unknown>();
    const held: CommitEventDto[] = [];
    let live = false;
    let terminal = false;
    const deliver = (event: CommitEventDto) => {
      if (terminal) return;
      terminal = event.event === "finished";
      onEvent(event);
    };
    channel.onmessage = (message) => {
      let event: CommitEventDto;
      try {
        event = parseCommitEventDto(message);
      } catch {
        event = unreadableEvent;
      }
      if (live) deliver(event);
      else held.push(event);
    };
    // One event at a time: a caller exception on one never stops the later ones (the terminal) from being
    // delivered; the first such exception is thrown when the drain is done.
    const drain = () => {
      live = true;
      let failure: { error: unknown } | undefined;
      for (let event = held.shift(); event; event = held.shift()) {
        try {
          deliver(event);
        } catch (error) {
          failure ??= { error };
        }
      }
      if (failure) throw failure.error;
    };
    return command(
      "commit", { repositoryId, worktreePathRaw, plan, snapshotToken, onEvent: channel }, parseCommitStartedDto,
    ).then((result) => {
      if (result.ok) {
        setTimeout(drain, 0);
      } else {
        // Refused or malformed: nothing started, so held and late events are ignored.
        live = terminal = true;
        held.length = 0;
      }
      return result;
    });
  },
  cancelCommit: (operationId) => command("cancel_commit", { operationId }, parseAcknowledgement),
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

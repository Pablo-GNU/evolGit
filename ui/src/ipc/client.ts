import { Channel, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  parseAcceptHostKeyDto, parseCloneEventDto, parseCloneStartedDto, parseCommitContextDto, parseCommitEventDto, parseCommitPreviewDto, parseCommitStartedDto, parseEnableEnvironmentDto, parseEnvironmentEntryDto, parseInstallAgentDto, parseIpcError, parseLocationCheckDto, parseOpenRepositoryDto, parseRecentRepositoryList, parseWorktreeDto,
  parseDiscardLockDto, parseDiscardPreviewDto, parseDiscardResultDto, parseStageEventDto, parseWorktreeDiffDto, parseWorktreeStatusDto,
} from "./guards";
import type {
  AcceptHostKeyDto, CloneEventDto, ClonePlanDto, CloneStartedDto, CommitContextDto, CommitEventDto, CommitPlanDto, CommitPreviewDto, CommitStartedDto, EnableEnvironmentDto, EnvironmentDto, EnvironmentEntryDto, InstallAgentDto, IpcError, LocationCheckDto, OpenRepositoryDto, RecentRepositoryDto,
  DiscardPreviewDto, DiscardResultDto, StageEventDto, StageLockDto, WorktreeDiffDto, WorktreeDiffRequest,
  WorktreeDiscardPreviewRequest, WorktreeDiscardRequest, WorktreeDto, WorktreeStageRequest, WorktreeStatusDto,
} from "./types";

// Command failures are data, not rejected promises. The picker returns null on
// cancellation and rejects with IpcError on failure to keep its nullable API.
export type IpcResult<T> = { ok: true; value: T } | { ok: false; error: IpcError };

export interface IpcClient {
  // One repository is one handle (D2): the answer says whether this call registered it, or whether it is the
  // tab that already has it, whose `id` Open switches to.
  openRepository(path: string): Promise<IpcResult<OpenRepositoryDto>>;
  // The read-only check Open runs before it opens anything: one state for an environment and a path, and no
  // registered repository, so typing a path never changes what is open. `url` is the Clone dialog's source URL
  // (T14): with it a destination that already holds that clone answers alreadyCloned; Open sends none.
  checkLocation(path: string, url?: string): Promise<IpcResult<LocationCheckDto>>;
  listWorktrees(repositoryId: string): Promise<IpcResult<WorktreeDto[]>>;
  worktreeStatus(repositoryId: string, worktreePathRaw: string): Promise<IpcResult<WorktreeStatusDto>>;
  worktreeDiff(request: WorktreeDiffRequest): Promise<IpcResult<WorktreeDiffDto>>;
  // Lock and changed-path events arrive during the write; the invoke itself returns fresh status or the refusal.
  worktreeStage(
    request: WorktreeStageRequest, onEvent: (event: StageEventDto) => void,
  ): Promise<IpcResult<WorktreeStatusDto>>;
  worktreeDiscardPreview(request: WorktreeDiscardPreviewRequest): Promise<IpcResult<DiscardPreviewDto>>;
  // Production always refuses confirmation with discard_unavailable until recovery is proven.
  worktreeDiscard(
    request: WorktreeDiscardRequest, onEvent: (event: StageLockDto) => void,
  ): Promise<IpcResult<DiscardResultDto>>;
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
  // Clone: the destination path decides the environment that runs Git, so a distribution destination is refused
  // until its agent can clone. Answers at once with the operation id; the output, the phases and the typed
  // result then arrive at `onEvent` in order, the "finished" event last and only once.
  clone(plan: ClonePlanDto, onEvent: (event: CloneEventDto) => void): Promise<IpcResult<CloneStartedDto>>;
  // Asks the running clone to stop; what it left at the destination arrives as its final event.
  cancelClone(operationId: string): Promise<IpcResult<void>>;
  // Accepts exactly the host key the screen showed, in the environment whose known_hosts is written. A key that is
  // not presented now, a changed key or an unwritable file comes back as the answer's own refusal.
  acceptHostKey(request: AcceptHostKeyRequest): Promise<IpcResult<AcceptHostKeyDto>>;
  pickFolder(): Promise<string | null>;
}

// The arguments of `accept_host_key`: what the host-key confirmation showed and the user confirmed.
export interface AcceptHostKeyRequest {
  environment: EnvironmentDto;
  host: string;
  port: number;
  keyType: string;
  fingerprintSha256: string;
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

// The same for a clone: its dialog waits for a terminal event too.
const unreadableCloneEvent: CloneEventDto = {
  event: "finished",
  result: { outcome: "error", code: "internal_error", message: "Unexpected IPC event" },
};

const finished = (event: { event: string }): boolean => event.event === "finished";

// How one streamed command's events are read: only decoding is guarded, and a shape the UI cannot read stands
// for the terminal event instead of leaving the dialog waiting.
interface Streamed<E> {
  parse: (value: unknown) => E;
  unreadable: E;
}

// A command that answers at once and then streams: at most one terminal event reaches the caller, and none
// before the caller has the answer with the operation id (a refusal found at once can reach the channel ahead
// of it): events are held until the caller's continuation has run, then delivered in order.
function streamed<T, E>(
  name: string,
  args: (channel: Channel<unknown>) => Record<string, unknown>,
  parse: (value: unknown) => T,
  stream: Streamed<E>,
  onEvent: (event: E) => void,
): Promise<IpcResult<T>> {
  const channel = new Channel<unknown>();
  const held: E[] = [];
  let live = false;
  let terminal = false;
  const deliver = (event: E) => {
    if (terminal) return;
    terminal = finished(event as { event: string });
    onEvent(event);
  };
  channel.onmessage = (message) => {
    let event: E;
    try {
      event = stream.parse(message);
    } catch {
      event = stream.unreadable;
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
  return command(name, args(channel), parse).then((result) => {
    if (result.ok) {
      setTimeout(drain, 0);
    } else {
      // Refused or malformed: nothing started, so held and late events are ignored.
      live = terminal = true;
      held.length = 0;
    }
    return result;
  });
}

// A worktree write streams lock progress; only the invoke owns its result.
function worktreeWrite<T, E>(
  name: string, request: object, parseResult: (value: unknown) => T,
  parseEvent: (value: unknown) => E, onEvent: (event: E) => void,
): Promise<IpcResult<T>> {
  const channel = new Channel<unknown>();
  channel.onmessage = (message) => {
    let event: E;
    try {
      event = parseEvent(message);
    } catch {
      return; // Do not display malformed progress.
    }
    onEvent(event);
  };
  return command(name, { request, onEvent: channel }, parseResult);
}

export const tauriIpcClient: IpcClient = {
  openRepository: (path) => command("open_repository", { path }, parseOpenRepositoryDto),
  checkLocation: (path, url) =>
    command("check_location", url === undefined ? { path } : { path, url }, parseLocationCheckDto),
  listWorktrees: (repositoryId) => command("list_worktrees", { repositoryId }, (value) => {
    if (!Array.isArray(value)) throw new TypeError("Invalid IPC worktree list");
    return Array.from(value, parseWorktreeDto);
  }),
  worktreeStatus: (repositoryId, worktreePathRaw) =>
    command("worktree_status", { repositoryId, worktreePathRaw }, parseWorktreeStatusDto),
  worktreeDiff: (request) => command("worktree_diff", { request }, parseWorktreeDiffDto),
  worktreeStage: (request, onEvent) =>
    worktreeWrite("worktree_stage", request, parseWorktreeStatusDto, parseStageEventDto, onEvent),
  worktreeDiscardPreview: (request) => command("worktree_discard_preview", { request }, parseDiscardPreviewDto),
  worktreeDiscard: (request, onEvent) =>
    worktreeWrite("worktree_discard", request, parseDiscardResultDto, parseDiscardLockDto, onEvent),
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
    return streamed(
      "commit",
      (channel) => ({ repositoryId, worktreePathRaw, plan, snapshotToken, onEvent: channel }),
      parseCommitStartedDto,
      { parse: parseCommitEventDto, unreadable: unreadableEvent },
      onEvent,
    );
  },
  cancelCommit: (operationId) => command("cancel_commit", { operationId }, parseAcknowledgement),
  clone(plan, onEvent) {
    return streamed(
      "clone",
      (channel) => ({ plan, onEvent: channel }),
      parseCloneStartedDto,
      { parse: parseCloneEventDto, unreadable: unreadableCloneEvent },
      onEvent,
    );
  },
  cancelClone: (operationId) => command("cancel_clone", { operationId }, parseAcknowledgement),
  acceptHostKey: (request) => command("accept_host_key", { ...request }, parseAcceptHostKeyDto),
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

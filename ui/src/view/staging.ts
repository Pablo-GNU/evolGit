import type { createCooldown } from "../guard";
import type { IpcClient } from "../ipc/client";
import type { WorktreeStatusDto } from "../ipc/types";
import { errorMessage } from "./messages";
import type { StageAction, TreeTarget } from "./working-tree";

const lock = "Another Git process is using this repository (index.lock).";
const locked = `${lock} Still busy`;
const drift = "The working tree changed. Nothing was written. Review the refreshed changes.";

export interface StageNotice { text: string; changedPath?: string; lockPath?: string; retry?: boolean }
const verb = (action: StageAction) => action.direction === "stage" ? "Staged" : "Unstaged";

// One pipeline for all stage controls and Retry. The backend owns exclusion and drift/lock checks; the UI retains
// the exact reviewed scope, never substituting a refreshed hunk at the same ordinal after a refusal.
export function createStaging(input: {
  target: TreeTarget;
  write: IpcClient["worktreeStage"];
  snapshot: () => string | undefined;
  bulk: () => StageAction | undefined;
  refresh: (status?: WorktreeStatusDto) => Promise<void>;
  changed: (announcement?: string) => void;
  cooldown: ReturnType<typeof createCooldown>;
}) {
  let running = false;
  let notice: StageNotice | undefined;
  let retry: { action: StageAction; snapshotToken?: string } | undefined;
  function show(next?: StageNotice) {
    const announcement = notice?.text === next?.text ? undefined : next?.text;
    notice = next;
    input.changed(announcement);
  }
  async function run(action: StageAction, snapshotToken = input.snapshot()) {
    if (running || !snapshotToken || !input.snapshot()) return;
    const { direction, scope } = action;
    const object = scope.kind === "all" ? [input.target.worktreePathRaw] :
      [input.target.worktreePathRaw, scope.pathRaw, scope.kind === "hunk" ? scope.index : null];
    const key = input.cooldown.key(input.target.repositoryId, object, direction);
    if (input.cooldown.blocked(key)) return;
    running = true;
    retry = undefined;
    show();
    let lockPath: string | undefined;
    let receiving = true;
    const result = await input.write({ ...input.target, direction, scope, snapshotToken }, (event) => {
      if (!receiving) return;
      lockPath = event.path;
      if ("event" in event) {
        receiving = false;
        show({ text: locked, lockPath });
      } else {
        show({ text: `${lock} Retrying… attempt ${event.attempt} of ${event.max}` });
      }
    });
    receiving = false;
    if (result.ok) {
      await input.refresh(result.value);
      running = false;
      notice = undefined;
      input.changed(`${verb(action)} ${action.description}${action.fileName ? ` · ${action.fileName}` : ""}`);
      return;
    }

    const error = result.error;
    input.cooldown.arm(key);
    if (error.code === "stale_snapshot") {
      await input.refresh();
      running = false;
      // Bulk Retry deliberately starts from the refreshed selection in the same direction. If that would now be
      // the opposite operation, leave it to the toolbar. File/hunk actions are selected again in the refreshed diff.
      const refreshed = scope.kind === "all" && input.snapshot() ? input.bulk() : undefined;
      if (refreshed?.direction === direction) retry = { action: refreshed };
      if (scope.kind === "all") show({ text: drift, ...(retry && { retry: true }) });
      else show({
        changedPath: scope.pathRaw,
        text: `${action.fileName} changed on disk after this diff was shown. The diff was refreshed. Review it, then ${direction} again.`,
      });
      return;
    }
    if (error.code === "index_refresh_failed") await input.refresh();
    running = false;
    if (error.code === "index_locked") {
      retry = { action, snapshotToken };
      show({ text: locked, lockPath: lockPath ?? ".git/index.lock", retry: true });
    } else {
      const message = errorMessage(error);
      if (error.code === "write_busy") retry = { action, snapshotToken };
      show({ text: [message.title + ".", message.hint ?? message.detail].filter(Boolean).join(" "), ...(retry && { retry: true }) });
    }
  }
  return {
    running: () => running,
    notice: () => notice,
    run: (action: StageAction) => run(action),
    retryAction: () => retry?.action,
    retry: () => retry && run(retry.action, retry.snapshotToken),
    clear() { if (!running) { notice = retry = undefined; } },
  };
}
export type Staging = ReturnType<typeof createStaging>;

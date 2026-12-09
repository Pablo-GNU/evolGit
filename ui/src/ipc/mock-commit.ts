// Mock commit runs (build:mock / dev:mock only): the events a real commit sends, on timers, so that the composer can
// be exercised without Git. The scenario is chosen by the repository path (see mock.ts): ok, a hook that refuses,
// identity unset, a staged set that changes once under the editor, and a hook that never ends until Cancel.
import type { CommitEventDto, IpcError } from "./types";

export type CommitKind = "ok" | "hook" | "identity" | "stale" | "slow";
export interface CommitState {
  kind: CommitKind;
  // A commit went through: nothing is staged any more.
  committed: boolean;
  // The staged set changed from outside once (the stale scenario).
  late: boolean;
  // The last snapshot token issued, as its sequence number.
  token: number;
}
export const newCommitState = (kind: CommitKind): CommitState => ({ kind, committed: false, late: false, token: 0 });

const STEP_MS = 70;
const HEAD = { state: "commit", oid: "0123456789abcdef0123456789abcdef01234567" } as const;
const running = new Map<string, { onEvent: (event: CommitEventDto) => void; timers: ReturnType<typeof setTimeout>[] }>();
let operations = 0;

function finish(state: CommitState, kind: CommitKind, errorFor: (code: string) => IpcError): CommitEventDto {
  if (kind === "hook") {
    return { event: "finished", result: { outcome: "failed", code: 1, output: { stdout: "running pre-commit\n", stderr: "lint: 2 problems\n", truncated: false } } };
  }
  if (kind === "identity" || (kind === "stale" && !state.late)) {
    const error = errorFor(kind === "identity" ? "identity_unset" : "stale_snapshot");
    if (kind === "stale") state.late = true;
    return { event: "finished", result: { outcome: "error", code: error.code, message: error.message } };
  }
  state.committed = true;
  return { event: "finished", result: { outcome: "committed", head: HEAD, cancelIncomplete: false, treeCheckFailed: false } };
}

// Starts a commit and returns its operation id; the events follow, "finished" last.
export function startMockCommit(state: CommitState, onEvent: (event: CommitEventDto) => void, errorFor: (code: string) => IpcError): string {
  const id = `op-${++operations}`;
  const timers: ReturnType<typeof setTimeout>[] = [];
  running.set(id, { onEvent, timers });
  const send = (step: number, event: () => CommitEventDto) => timers.push(setTimeout(() => {
    const sent = event();
    if (sent.event === "finished") running.delete(id);
    onEvent(sent);
  }, step * STEP_MS));
  const noisy = state.kind === "ok" || state.kind === "hook" || state.kind === "slow" || (state.kind === "stale" && state.late);
  if (noisy) {
    send(1, () => ({ event: "output", seq: 0, stream: "stdout", text: "running pre-commit\n" }));
    send(2, () => ({ event: "output", seq: 1, stream: "stderr", text: "lint: 2 problems\n" }));
  }
  // The slow hook waits for Cancel.
  if (state.kind !== "slow") send(noisy ? 3 : 1, () => finish(state, state.kind, errorFor));
  return id;
}

// True when the commit was running and is now stopped (its "finished" event follows).
export function cancelMockCommit(operationId: string): boolean {
  const run = running.get(operationId);
  if (!run) return false;
  for (const timer of run.timers) clearTimeout(timer);
  running.delete(operationId);
  setTimeout(() => run.onEvent({ event: "finished", result: { outcome: "cancelled", head: HEAD, headMoved: false } }), STEP_MS);
  return true;
}

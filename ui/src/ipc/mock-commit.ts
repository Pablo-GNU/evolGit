// Mock commit runs (build:mock / dev:mock only): the events a real commit sends, on timers, so that the composer can
// be exercised without Git. The scenario is chosen by the repository path (see mock.ts): ok, a hook that refuses,
// identity unset, a staged set that changes once under the editor, a hook that never ends until Cancel, a tip that is
// already on the upstream or missing, and a repository whose Git configuration signs commits (and whose signature fails).
import type { CommitEventDto, CommitPlanDto, HeadDto, IpcError, TipCommitDto } from "./types";

export type CommitKind = "ok" | "hook" | "identity" | "stale" | "slow" | "published" | "unborn" | "signing";
export interface CommitState {
  kind: CommitKind;
  // HEAD's commit as the amend card shows it; absent on an unborn branch. A commit or an amend replaces it.
  tip: TipCommitDto | undefined;
  // `commit.gpgsign` in the repository's Git configuration.
  gpgsign: boolean;
  // A commit went through: nothing is staged any more.
  committed: boolean;
  // The staged set changed from outside once (the stale scenario).
  late: boolean;
  // The last snapshot token issued, as its sequence number.
  token: number;
}
const LOCAL_TIP: TipCommitDto = {
  sha: "0123456789abcdef0123456789abcdef01234567", subject: "Add the parser", body: "It reads the input.", published: false,
};
export const newCommitState = (kind: CommitKind): CommitState => ({
  kind, tip: kind === "unborn" ? undefined : { ...LOCAL_TIP, published: kind === "published" }, gpgsign: kind === "signing",
  committed: false, late: false, token: 0,
});

const STEP_MS = 70;
let commits = 0;
const nextHead = () => ({ state: "commit", oid: `${String(++commits).padStart(2, "0")}cdef0123456789abcdef0123456789abcdef01` }) as const;
const running = new Map<string, { onEvent: (event: CommitEventDto) => void; timers: ReturnType<typeof setTimeout>[]; head: HeadDto }>();
let operations = 0;

const signs = (state: CommitState, plan: CommitPlanDto) => plan.signing === "sign" || (plan.signing === "followConfig" && state.gpgsign);

function finish(state: CommitState, plan: CommitPlanDto, errorFor: (code: string) => IpcError): CommitEventDto {
  const { kind } = state;
  if (kind === "hook") {
    return { event: "finished", result: { outcome: "failed", code: 1, output: { stdout: "running pre-commit\n", stderr: "lint: 2 problems\n", truncated: false } } };
  }
  if (kind === "signing" && signs(state, plan)) {
    return { event: "finished", result: { outcome: "failed", code: 128, output: { stdout: "", stderr: "error: gpg failed to sign the data\nfatal: failed to write commit object\n", truncated: false } } };
  }
  if (kind === "identity" || (kind === "stale" && !state.late)) {
    const error = errorFor(kind === "identity" ? "identity_unset" : "stale_snapshot");
    if (kind === "stale") state.late = true;
    return { event: "finished", result: { outcome: "error", code: error.code, message: error.message } };
  }
  // A reword keeps the staged changes; every other commit consumes them.
  if (plan.mode !== "reword") state.committed = true;
  const [subject = "", ...rest] = plan.message.split("\n\n");
  const head = nextHead();
  state.tip = { sha: head.oid, subject, body: rest.join("\n\n"), published: false };
  return { event: "finished", result: { outcome: "committed", head, cancelIncomplete: false, treeCheckFailed: false } };
}

// Starts a commit and returns its operation id; the events follow, "finished" last.
export function startMockCommit(state: CommitState, plan: CommitPlanDto, onEvent: (event: CommitEventDto) => void, errorFor: (code: string) => IpcError): string {
  const id = `op-${++operations}`;
  const timers: ReturnType<typeof setTimeout>[] = [];
  running.set(id, { onEvent, timers, head: state.tip ? { state: "commit", oid: state.tip.sha } : { state: "unborn" } });
  const send = (step: number, event: () => CommitEventDto) => timers.push(setTimeout(() => {
    const sent = event();
    if (sent.event === "finished") running.delete(id);
    onEvent(sent);
  }, step * STEP_MS));
  const noisy = !(state.kind === "identity" || (state.kind === "stale" && !state.late));
  if (noisy) {
    send(1, () => ({ event: "output", seq: 0, stream: "stdout", text: "running pre-commit\n" }));
    send(2, () => ({ event: "output", seq: 1, stream: "stderr", text: "lint: 2 problems\n" }));
  }
  // The slow hook waits for Cancel.
  if (state.kind !== "slow") send(noisy ? 3 : 1, () => finish(state, plan, errorFor));
  return id;
}

// True when the commit was running and is now stopped (its "finished" event follows).
export function cancelMockCommit(operationId: string): boolean {
  const run = running.get(operationId);
  if (!run) return false;
  for (const timer of run.timers) clearTimeout(timer);
  running.delete(operationId);
  setTimeout(() => run.onEvent({ event: "finished", result: { outcome: "cancelled", head: run.head, headMoved: false } }), STEP_MS);
  return true;
}

// Mock commit runs (build:mock / dev:mock only): the events a real commit sends, on timers, so that the composer can
// be exercised without Git. The scenario is chosen by the repository path (see mock.ts): ok, a hook that refuses,
// identity unset, a staged set that changes once under the editor, a hook that never ends until Cancel, a tip that is
// already on the upstream or missing, a repository whose Git configuration signs commits (and whose signature fails), an
// index that stays locked for a few attempts, a hook that edits files, output that goes past the stream's cap, and the ways a
// stop can end (HEAD moved, the staged files changed, Git not fully stopped), a reword whose tree cannot be checked, another
// commit still running, and a preview that cannot be made.
import type { CommitEventDto, CommitFinalDto, CommitPlanDto, HeadDto, IpcError, TipCommitDto } from "./types";

export type CommitKind =
  | "ok" | "hook" | "identity" | "stale" | "slow" | "published" | "unborn" | "signing" | "locked" | "hookedit" | "capped" | "cappedfail"
  | "moved" | "indexchanged" | "stuck" | "unchecked" | "busy" | "nopreview";
export interface CommitState {
  kind: CommitKind;
  // HEAD's commit as the amend card shows it; absent on an unborn branch. A commit or an amend replaces it.
  tip: TipCommitDto | undefined;
  // `commit.gpgsign` in the repository's Git configuration.
  gpgsign: boolean;
  // A commit went through: nothing is staged any more.
  committed: boolean;
  // The staged set changed from outside once (the stale scenario), or the lock was held once (the locked scenario).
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
// A run that waits for Cancel and what Cancel does to it.
const waits: Partial<Record<CommitKind, (head: HeadDto) => CommitFinalDto>> = {
  slow: (head) => ({ outcome: "cancelled", head, headMoved: false }),
  capped: (head) => ({ outcome: "cancelled", head, headMoved: false }),
  moved: (head) => ({ outcome: "cancelled", head, headMoved: true }),
  indexchanged: (head) => ({ outcome: "cancelled", head, headMoved: false, indexChanged: true }),
  stuck: (head) => ({ outcome: "cancelIncomplete", head }),
};
const running = new Map<string, { onEvent: (event: CommitEventDto) => void; timers: ReturnType<typeof setTimeout>[]; cancelled: CommitFinalDto }>();
let operations = 0;

const signs = (state: CommitState, plan: CommitPlanDto) => plan.signing === "sign" || (plan.signing === "followConfig" && state.gpgsign);


function finish(state: CommitState, plan: CommitPlanDto, errorFor: (code: string) => IpcError): CommitEventDto {
  const { kind } = state;
  if (kind === "hook" && !plan.skipHooks) {
    return { event: "finished", result: { outcome: "failed", code: 1, output: { stdout: "running pre-commit\n", stderr: "lint: 2 problems\n", truncated: false } } };
  }
  if (kind === "cappedfail") {
    return { event: "finished", result: { outcome: "failed", code: 1, output: { stdout: "hook: checking file 9\n", stderr: "lint: 3 problems\n", truncated: true } } };
  }
  if (kind === "signing" && signs(state, plan)) {
    return { event: "finished", result: { outcome: "failed", code: 128, output: { stdout: "", stderr: "error: gpg failed to sign the data\nfatal: failed to write commit object\n", truncated: false } } };
  }
  if (kind === "identity" || ((kind === "stale" || kind === "locked") && !state.late)) {
    const error = errorFor(kind === "identity" ? "identity_unset" : kind === "stale" ? "stale_snapshot" : "index_locked");
    if (kind !== "identity") state.late = true;
    return { event: "finished", result: { outcome: "error", code: error.code, message: error.message } };
  }
  // A reword keeps the staged changes; every other commit consumes them.
  if (plan.mode !== "reword") state.committed = true;
  const [subject = "", ...rest] = plan.message.split("\n\n");
  const head = nextHead();
  state.tip = { sha: head.oid, subject, body: rest.join("\n\n"), published: false };
  if (kind === "hookedit" && plan.mode === "reword") return { event: "finished", result: { outcome: "rewordChangedTree", newHead: head.oid } };
  return { event: "finished", result: { outcome: "committed", head, cancelIncomplete: false, treeCheckFailed: kind === "unchecked" && plan.mode === "reword" } };
}

// Starts a commit and returns its operation id; the events follow, "finished" last.
export function startMockCommit(state: CommitState, plan: CommitPlanDto, onEvent: (event: CommitEventDto) => void, errorFor: (code: string) => IpcError): string {
  const id = `op-${++operations}`;
  const timers: ReturnType<typeof setTimeout>[] = [];
  const head: HeadDto = state.tip ? { state: "commit", oid: state.tip.sha } : { state: "unborn" };
  running.set(id, { onEvent, timers, cancelled: (waits[state.kind] ?? waits["slow"] as (head: HeadDto) => CommitFinalDto)(head) });
  let step = 0;
  const send = (event: () => CommitEventDto) => timers.push(setTimeout(() => {
    const sent = event();
    if (sent.event === "finished") running.delete(id);
    onEvent(sent);
  }, ++step * STEP_MS));
  let seq = 0;
  const out = (text: string, stream: "stdout" | "stderr" = "stdout") => send(() => ({ event: "output", seq: seq++, stream, text }));
  const { kind } = state;
  const refusesAtOnce = kind === "identity" || (kind === "stale" && !state.late);
  if (kind === "locked" && !state.late) {
    for (const attempt of [1, 2, 3]) send(() => ({ event: "waitingForLock", attempt, max: 3, path: "/repo/.git/index.lock" }));
  } else if (kind === "capped" || kind === "cappedfail") {
    for (const n of [1, 2, 3]) out(`hook: checking file ${n}\n`);
    send(() => ({ event: "outputCapped", limitBytes: 60 }));
    // On WSL a second one can follow, and its limit is the bytes delivered.
    send(() => ({ event: "outputCapped", limitBytes: 72 }));
  } else if (kind === "signing" && signs(state, plan)) {
    out("error: gpg failed to sign the data\n", "stderr");
    out("fatal: failed to write commit object\n", "stderr");
  } else if (kind === "slow" || kind === "moved" || kind === "indexchanged" || kind === "stuck") {
    out("running pre-commit\n");
    out("Waiting for lint checks to finish…\n");
  } else if (!refusesAtOnce && !(kind === "hook" && plan.skipHooks)) {
    out("running pre-commit\n");
    out(kind === "hook" ? "lint: 2 problems\n" : "lint: ok\n", kind === "hook" ? "stderr" : "stdout");
  }
  // The runs that wait (a slow hook, a capped stream, the stops that end badly) finish only when Cancel comes.
  if (waits[kind] === undefined) send(() => finish(state, plan, errorFor));
  return id;
}

// True when the commit was running and is now stopped (its "finished" event follows).
export function cancelMockCommit(operationId: string): boolean {
  const run = running.get(operationId);
  if (!run) return false;
  for (const timer of run.timers) clearTimeout(timer);
  running.delete(operationId);
  setTimeout(() => run.onEvent({ event: "finished", result: run.cancelled }), STEP_MS);
  return true;
}

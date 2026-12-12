import type { CommitContextDto, CommitFinalDto, CommitPlanDto, IpcError } from "../ipc/types";
import type { CommitDraft } from "./drafts";
import { failedLog, liveText, type HookLog } from "./hook-log";
import { errorMessage } from "./messages";
import { changeRow, type StatusRow } from "./status";

// Board wording and rules of #commit-composer (design/evolgit-desktop/01-workbench.html: syncComposer, commitBlock,
// addCoauthor, submitCommit), reduced to what the commit IPC provides.
const SUBJECT_LIMIT = 72;

export interface SubjectCounter { text: string; long: boolean }
export function subjectCounter(subject: string): SubjectCounter {
  const length = Array.from(subject).length;
  return length > SUBJECT_LIMIT
    ? { text: `Subject is long · ${length} / ${SUBJECT_LIMIT}`, long: true }
    : { text: `${length} / ${SUBJECT_LIMIT}`, long: false };
}

// Why the commit is refused, and the control of the editor that fixes it (none when no control does: nothing staged,
// a commit running). `reason` is "" when nothing blocks it. The board's commitBlock.
export interface CommitBlock { reason: string; focus?: "commit-message" | "commit-confirm-skip" | "commit-amend" }
// The first cause that blocks the commit. `allowEmpty` is the effective one (see commitPlan).
export function commitBlocked(input: {
  running: boolean; confirming: "" | "skip" | "commit"; amend: boolean; tipChanged: boolean; stagedTotal: number; allowEmpty: boolean; subject: string;
}): CommitBlock {
  if (input.running) return { reason: "Commit in progress" };
  if (input.confirming !== "") return { reason: "Confirm whether to skip hooks", focus: "commit-confirm-skip" };
  if (input.amend && input.tipChanged) {
    return { reason: "Branch tip changed. Turn Amend off and on to load the new commit.", focus: "commit-amend" };
  }
  if (!input.amend && input.stagedTotal === 0 && !input.allowEmpty) return { reason: "Stage changes to commit" };
  return input.subject.trim() ? { reason: "" } : { reason: "Enter a commit subject", focus: "commit-message" };
}

// "Name <email>" as Rust accepts it (no control characters or angle brackets, no spaces in the email); Rust checks again.
const coAuthorPattern = /^([^<>\p{Cc}]+) <([^<>\s\p{Cc}]+@[^<>\s\p{Cc}]+)>$/u;
export function parseCoAuthor(text: string): string | undefined {
  const match = coAuthorPattern.exec(text.trim());
  const name = match?.[1]?.trim();
  return match && name ? `${name} <${match[2]}>` : undefined;
}

// Allow empty counts only for a new commit with nothing staged (the board's effectiveAllowEmpty).
export const effectiveAllowEmpty = (draft: CommitDraft, stagedTotal: number) => !draft.amend && stagedTotal === 0 && draft.allowEmpty;

const signingPlan = { follow: "followConfig", on: "sign", off: "noSign" } as const;
export function commitPlan(draft: CommitDraft, stagedTotal: number): CommitPlanDto {
  const subject = draft.subject.trim();
  const body = draft.body.trim();
  return {
    message: body ? `${subject}\n\n${body}` : subject,
    mode: draft.amend ? (draft.reword ? "reword" : "amend") : "new",
    resetAuthor: draft.amend !== null && draft.resetAuthor,
    skipHooks: draft.skip, signOff: draft.signOff, signing: signingPlan[draft.signing],
    allowEmpty: effectiveAllowEmpty(draft, stagedTotal), coAuthors: [...draft.coAuthors],
  };
}

export const stagedRows = (context: CommitContextDto): StatusRow[] => context.staged.files.map(changeRow);

export interface CommitOutcome {
  // The commit exists: the editor closes and the draft is cleared.
  committed: boolean;
  icon: "check" | "alert";
  status: string;
  consequence?: string;
  // Git's output or the explanation of a refusal, shown with its line breaks.
  detail?: { label: string; text: string };
  // The staged set or HEAD differ from what was reviewed: read the staged changes again.
  refresh: boolean;
  // Git refused the commit: the output of the hooks is shown unless Show hook output is Never.
  refused: boolean;
  // Retry (#commit-hook-retry) and Commit without hooks… (#commit-hook-skip) are offered.
  retry: boolean;
  withoutHooks: boolean;
  // What the live region speaks.
  announcement: string;
}

const shortOid = (oid: string) => oid.slice(0, 7);
type Fields = Omit<CommitOutcome, "announcement" | "refresh" | "retry" | "withoutHooks" | "refused"> & Partial<Pick<CommitOutcome, "refresh" | "retry" | "withoutHooks" | "refused">>;
// A commit that went through reads "status · notice" (the board's feedback); a refusal reads "status consequence".
function outcome(fields: Fields): CommitOutcome {
  const { refresh = false, retry = false, withoutHooks = false, refused = false, ...rest } = fields;
  const joined = rest.consequence ? `${rest.status}${rest.committed ? " ·" : ""} ${rest.consequence}` : rest.status;
  return { ...rest, refresh, retry, withoutHooks, refused, announcement: joined };
}

export function errorOutcome(error: IpcError): CommitOutcome {
  const message = errorMessage(error);
  return outcome({
    committed: false, icon: "alert", status: message.title, ...(message.hint && { consequence: message.hint }),
    detail: { label: "Details", text: message.detail }, refresh: error.code === "stale_snapshot",
    // A busy index is the one refusal a plain second try can fix.
    retry: error.code === "index_locked",
  });
}

export interface Attempt {
  // The short sha of the commit an amend replaced.
  amendedFrom: string | undefined;
  // The attempt asked for a signature, and for the hooks to be skipped.
  signed: boolean;
  skipHooks: boolean;
  // What was streamed while it ran.
  log: HookLog;
}

// What the editor says while a commit runs (the board's #commit-hook-status, and whether #commit-hook-stop shows). The
// IPC names no hook and says nothing about hooks that do not exist, so "Running hooks…" stands for the whole run of a
// commit whose hooks are not skipped. A signed commit says it may wait for the signature: Cancel stops it there, and
// there is no Stop.
export function runningView(run: { signed: boolean; skipHooks: boolean; stopping: boolean; lock: string | undefined }):
{ status: { icon: "terminal" | "info"; text: string } | undefined; stop: boolean } {
  if (run.stopping) return { status: { icon: "info", text: "Stopping the commit…" }, stop: false };
  if (run.lock !== undefined) return { status: { icon: "info", text: run.lock }, stop: !run.signed };
  if (run.signed) {
    return { status: { icon: "info", text: "Waiting for signing. If Git needs a passphrase or key, Cancel stops the commit." }, stop: false };
  }
  return { status: run.skipHooks ? undefined : { icon: "terminal", text: "Running hooks…" }, stop: true };
}

// What the editor says when the commit ends. Only the finished events of the wire are handled.
export function commitOutcome(result: CommitFinalDto, attempt: Attempt): CommitOutcome {
  const skipped = attempt.skipHooks ? " · hooks skipped" : "";
  const named = (verb: string, sha: string | undefined) => (attempt.amendedFrom
    ? `Amended ${attempt.amendedFrom}${sha ? ` → ${sha}` : ""}` : `${verb}${sha ? ` ${sha}` : ""}`) + skipped;
  const streamed = liveText(attempt.log);
  const output = streamed ? { detail: { label: "Hook output", text: streamed } } : {};
  switch (result.outcome) {
    case "committed": {
      const notes = [
        ...(result.cancelIncomplete ? ["Cancel was requested, but part of Git is still running."] : []),
        ...(result.treeCheckFailed ? ["EvolGit could not check whether a hook changed the files of this reword."] : []),
      ];
      return outcome({
        // A commit that comes with a caution is not a plain success: it keeps its alert in the editor, as a hook's notice does.
        committed: true, icon: notes.length > 0 ? "alert" : "check", status: named("Committed", result.head.state === "commit" ? shortOid(result.head.oid) : undefined),
        ...(notes.length > 0 && { consequence: notes.join(" ") }), ...output,
      });
    }
    case "rewordChangedTree":
      return outcome({
        committed: true, icon: "alert", status: named("Committed", shortOid(result.newHead)),
        consequence: "A hook modified files while committing. Check what the commit contains.", ...output,
      });
    case "failed": {
      const text = failedLog(attempt.log, result.output);
      return outcome({
        committed: false, icon: "alert", status: `Git refused the commit${result.code === undefined ? "" : ` (exit ${result.code})`}`,
        consequence: attempt.signed ? "Nothing was committed. Signing was on: check the output for the signature error." : "Nothing was committed",
        ...(text && { detail: { label: "Hook output", text } }),
        retry: true, refused: true,
        // A failed signed commit may have failed in the signature, which skipping hooks does not fix.
        withoutHooks: !attempt.skipHooks && !attempt.signed,
      });
    }
    case "cancelled": {
      const stopped = attempt.signed || attempt.skipHooks ? "Commit stopped" : "Hook stopped";
      if (result.headMoved === false && !result.indexChanged) {
        return outcome({ committed: false, icon: "alert", status: `${stopped}. Nothing was committed.`, ...output });
      }
      const head = result.headMoved === undefined ? "EvolGit could not read whether HEAD moved."
        : result.headMoved ? "HEAD moved before Git stopped: check the history before committing again." : "Nothing was committed";
      return outcome({
        committed: false, icon: "alert", status: stopped, ...output,
        consequence: result.indexChanged ? `${head}${head.endsWith(".") ? "" : "."} The staged files changed: review them before committing again.` : head,
      });
    }
    case "cancelIncomplete":
      return outcome({
        committed: false, icon: "alert", status: "Commit stopped, but Git may not have stopped completely", ...output,
        consequence: "Part of Git's process tree may still be running, and the commit may exist. Check the history before committing again.",
      });
    case "error":
      return errorOutcome({ code: result.code, message: result.message });
  }
}

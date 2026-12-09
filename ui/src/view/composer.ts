import type { CommitContextDto, CommitFinalDto, CommitPlanDto, IpcError } from "../ipc/types";
import type { CommitDraft } from "./drafts";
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

// The first cause that blocks the commit, or "" when nothing does. `allowEmpty` is the effective one (see commitPlan).
export function commitBlocked(input: {
  running: boolean; confirming: boolean; amend: boolean; tipChanged: boolean; stagedTotal: number; allowEmpty: boolean; subject: string;
}): string {
  if (input.running) return "Commit in progress";
  if (input.confirming) return "Confirm whether to skip hooks";
  if (input.amend && input.tipChanged) return "Branch tip changed. Turn Amend off and on to load the new commit.";
  if (!input.amend && input.stagedTotal === 0 && !input.allowEmpty) return "Stage changes to commit";
  return input.subject.trim() ? "" : "Enter a commit subject";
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
  // Git's retained output or the explanation of a refusal, shown with its line breaks.
  detail?: { label: string; text: string };
  // The staged set or HEAD differ from what was reviewed: read the staged changes again.
  refresh: boolean;
  // What the live region speaks.
  announcement: string;
}

const shortOid = (oid: string) => oid.slice(0, 7);
function outcome(fields: Omit<CommitOutcome, "announcement" | "refresh"> & { refresh?: boolean }): CommitOutcome {
  const { refresh = false, ...rest } = fields;
  return { ...rest, refresh, announcement: rest.consequence ? `${rest.status} ${rest.consequence}` : rest.status };
}

export function errorOutcome(error: IpcError): CommitOutcome {
  const message = errorMessage(error);
  return outcome({
    committed: false, icon: "alert", status: message.title, ...(message.hint && { consequence: message.hint }),
    detail: { label: "Details", text: message.detail }, refresh: error.code === "stale_snapshot",
  });
}

// What the editor says when the commit ends. `amendedFrom` is the short sha of the commit an amend replaced, and `signed`
// whether the attempt asked for a signature: a refused signature is a refusal of the commit and never reads as success.
// Only the finished events of the wire are handled; hook names and per-hook states are T11's.
export function commitOutcome(result: CommitFinalDto, attempt: { amendedFrom: string | undefined; signed: boolean }): CommitOutcome {
  const named = (verb: string, sha: string | undefined) => (attempt.amendedFrom
    ? `Amended ${attempt.amendedFrom}${sha ? ` → ${sha}` : ""}` : `${verb}${sha ? ` ${sha}` : ""}`);
  switch (result.outcome) {
    case "committed": {
      const notes = [
        ...(result.cancelIncomplete ? ["Cancel was requested, but part of Git is still running."] : []),
        ...(result.treeCheckFailed ? ["EvolGit could not check whether a hook changed the files of this reword."] : []),
      ];
      return outcome({
        committed: true, icon: "check", status: named("Committed", result.head.state === "commit" ? shortOid(result.head.oid) : undefined),
        ...(notes.length > 0 && { consequence: notes.join(" ") }),
      });
    }
    case "rewordChangedTree":
      return outcome({
        committed: true, icon: "alert", status: named("Committed", shortOid(result.newHead)),
        consequence: "A hook changed the files of the commit. Nothing was undone.",
      });
    case "failed": {
      const { stdout, stderr, truncated } = result.output;
      const output = [stdout, stderr].filter((part) => part !== "")
        .reduce((all, part) => (all === "" || all.endsWith("\n") ? all + part : `${all}\n${part}`), "");
      const text = truncated && output ? `… earlier output was dropped\n${output}` : output;
      return outcome({
        committed: false, icon: "alert", status: `Git refused the commit${result.code === undefined ? "" : ` (exit ${result.code})`}`,
        consequence: attempt.signed ? "Nothing was committed. Signing was on: check the output for the signature error." : "Nothing was committed",
        ...(text && { detail: { label: "Output", text } }),
      });
    }
    case "cancelled": {
      const head = result.headMoved === undefined ? "EvolGit could not read whether HEAD moved."
        : result.headMoved ? "HEAD moved before Git stopped: check the history before committing again." : "Nothing was committed";
      return outcome({
        committed: false, icon: "alert", status: "Commit stopped",
        consequence: result.indexChanged ? `${head}${head.endsWith(".") ? "" : "."} The staged files changed: review them before committing again.` : head,
      });
    }
    case "cancelIncomplete":
      return outcome({
        committed: false, icon: "alert", status: "Commit stopped, but Git may not have stopped completely",
        consequence: "Part of Git's process tree may still be running, and the commit may exist. Check the history before committing again.",
      });
    case "error":
      return errorOutcome({ code: result.code, message: result.message });
  }
}

import type { CommitContextDto, IpcError, WorktreeStatusDto } from "../ipc/types";
import type { LocationBanner } from "./messages";
import { changedPaths } from "./status";

// Board wording (design/evolgit-desktop/01-workbench.html: countLabel, render, syncComposer).
const countLabel = (count: number, word: string) => `${count} ${word}${count === 1 ? "" : "s"}`;

// The Working tree row's second line. "Fully staged" is a file in the staged group with no unstaged or conflicted
// entry: the board counts hunks, which the status does not provide.
export function workingTreeSummary(status: WorktreeStatusDto): string {
  const changed = changedPaths(status).size;
  if (changed === 0) return "No local changes";
  const { staged, unstaged, conflicted } = status.groups;
  const open = new Set([...unstaged, ...conflicted].map((item) => item.path.raw));
  const fully = new Set(staged.map((item) => item.path.raw).filter((raw) => !open.has(raw))).size;
  return `${countLabel(changed, "changed file")} · ${countLabel(fully, "fully staged file")}`;
}

export interface StagedLabel { text: string; icon: "check" | "info" }
// The board counts staged hunks; the commit context counts staged files.
export const stagedLabel = (total: number): StagedLabel =>
  total > 0 ? { text: `${countLabel(total, "file")} staged`, icon: "check" } : { text: "Nothing staged", icon: "info" };

export interface DraftSummary { text: string; title: string; placeholder: boolean }
export function draftSummary(subject: string): DraftSummary {
  const trimmed = subject.trim();
  return { text: trimmed || "No message yet", title: trimmed, placeholder: trimmed === "" };
}

export interface TriggerModel { staged: StagedLabel; draft: DraftSummary }
export interface CommitsModel { summary: string | undefined; trigger: TriggerModel | undefined }

// The row needs only the status; the trigger also waits for the commit context, so the count is never guessed.
export function commitsModel(input: {
  status?: WorktreeStatusDto; context?: CommitContextDto; draftSubject: string;
}): CommitsModel {
  return {
    summary: input.status && workingTreeSummary(input.status),
    trigger: input.context && {
      staged: stagedLabel(input.context.staged.counts.total),
      draft: draftSummary(input.draftSubject),
    },
  };
}

export interface KeyLike {
  key: string; ctrlKey: boolean; altKey: boolean; metaKey: boolean; shiftKey: boolean; isComposing: boolean;
}
// Ctrl+Enter alone, as the board's workspace handler.
export const isCommitShortcut = (e: KeyLike): boolean =>
  e.key === "Enter" && e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey && !e.isComposing;

// A commit context that fails shows its real message in the error banner, except wsl_commit_unavailable while the
// location note (which offers to enable the distribution) is already showing: that note is the explanation.
export const commitContextErrorBanner = (error: IpcError, notes: readonly LocationBanner[]): boolean =>
  !(error.code === "wsl_commit_unavailable" && notes.length > 0);

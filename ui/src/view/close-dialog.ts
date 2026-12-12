// The close confirmation of design/evolgit-desktop/01-workbench.html (#close-repository-copy): what stays untouched
// when a tab closes, in the board's order and words. Closing a tab only closes the app's handle (D3), so the
// confirmation says that nothing is deleted from disk, repeats the changed files and a paused merge, and warns about
// the draft only when that tab has one (D18).
import type { MessageDraft } from "./drafts";

export type CloseLineId =
  | "close-repository-disk"
  | "close-repository-files"
  | "close-repository-merge"
  | "close-repository-draft";

export interface CloseLine { id: CloseLineId; text: string }
export interface CloseView { title: string; lines: CloseLine[] }

export interface CloseInput {
  // The tab's name, as the strip reads it.
  name: string;
  // Distinct changed paths of the tab's shown worktree; zero or absent when nothing changed or nothing was read.
  changed?: number;
  // The branch of the worktree whose merge is paused.
  merge?: string;
  // The tab holds an unsaved commit draft.
  draft: boolean;
}

export const DRAFT_LINE = "Its unsaved commit message will be lost.";

export function closeCopy(input: CloseInput): CloseView {
  const lines: CloseLine[] = [{ id: "close-repository-disk", text: "Nothing is deleted from disk." }];
  const changed = input.changed ?? 0;
  if (changed > 0) {
    lines.push({
      id: "close-repository-files",
      text: changed === 1 ? "1 changed file stays as it is." : `${changed} changed files stay as they are.`,
    });
  }
  if (input.merge) lines.push({ id: "close-repository-merge", text: `The merge in ${input.merge} stays paused.` });
  if (input.draft) lines.push({ id: "close-repository-draft", text: DRAFT_LINE });
  return { title: `Close ${input.name}?`, lines };
}

// The board counts a draft by its message: an empty or whitespace-only subject and body is no draft at all.
export function hasDraft(draft: Pick<MessageDraft, "subject" | "body">): boolean {
  return draft.subject.trim() !== "" || draft.body.trim() !== "";
}

// The board's #feedback line for a closed tab; the app's status line carries it (T12 kept #status instead of #feedback).
export function closedMessage(name: string): string {
  return `${name} tab closed · Nothing deleted from disk`;
}

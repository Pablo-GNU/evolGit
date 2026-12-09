import type { SigningConfigDto, TipCommitDto } from "../ipc/types";
import type { CommitDraft } from "./drafts";

// Wording and rules of the Commit, Signing and Advanced groups of #commit-composer
// (design/evolgit-desktop/01-workbench.html: changeAmend, requestSkip, syncComposer), over the commit context.
export const shortSha = (sha: string) => sha.slice(0, 7);

// Turning Amend on loads the tip's message and keeps what was typed; turning it off brings that back.
export function enableAmend(draft: CommitDraft, tip: TipCommitDto | undefined): CommitDraft {
  if (!tip || draft.amend) return draft;
  const { subject, body, coAuthors, coAuthorInput } = draft;
  return {
    ...draft, subject: tip.subject, body: tip.body, coAuthors: [], coAuthorInput: "",
    amend: { sha: tip.sha, stash: { subject, body, coAuthors: [...coAuthors], coAuthorInput } },
  };
}
export function withoutAmend(draft: CommitDraft): CommitDraft {
  if (!draft.amend) return draft;
  return { ...draft, ...draft.amend.stash, coAuthors: [...draft.amend.stash.coAuthors], amend: null, reword: false, resetAuthor: false };
}

export interface AmendCard { sha: string; title: string; warning: boolean; note: string }
// The board's #commit-replaces and #commit-upstream: a tip on the upstream warns about the force push.
export function amendCard(tip: TipCommitDto, upstream: string | undefined): AmendCard {
  const note = tip.published
    ? `This commit is already on ${upstream ?? "its upstream"}. Amending replaces it; pushing it afterwards needs a force push, which EvolGit never does without asking.`
    : upstream ? `Not on ${upstream}` : "No upstream configured";
  return { sha: shortSha(tip.sha), title: tip.subject, warning: tip.published, note };
}

export interface SkipChange { draft: CommitDraft; announcement: string }
// Checking the box asks first (the board's "Confirm before skipping hooks" default) unless it was already confirmed.
export function setSkip(draft: CommitDraft, enabled: boolean): SkipChange {
  if (!enabled) return { draft: { ...draft, skip: false, confirming: false }, announcement: "Pre-commit and commit-msg hooks will run." };
  if (draft.skipConfirmed) return { draft: { ...draft, skip: true, confirming: false }, announcement: "Pre-commit and commit-msg hooks will be skipped." };
  return { draft: { ...draft, skip: true, confirming: true }, announcement: "Skip hooks for this commit? This skips pre-commit and commit-msg hooks only." };
}
export function resolveSkip(draft: CommitDraft, confirmed: boolean): SkipChange {
  return confirmed
    ? { draft: { ...draft, skip: true, skipConfirmed: true, confirming: false }, announcement: "Pre-commit and commit-msg hooks will be skipped." }
    : { draft: { ...draft, skip: false, confirming: false }, announcement: "Pre-commit and commit-msg hooks will run." };
}
// The help under the box shows only while hooks are skipped or the question is open; `rewrite` adds post-rewrite.
export function skipHelp(draft: CommitDraft): { text: string; rewrite: boolean } | undefined {
  return draft.skip || draft.confirming
    ? { text: "prepare-commit-msg and post-commit still run", rewrite: draft.amend !== null }
    : undefined;
}

export interface SubmitLabel { text: string; alert: boolean }
export function submitLabel(draft: CommitDraft): SubmitLabel {
  return { text: (draft.amend ? "Amend commit" : "Commit") + (draft.skip ? " · hooks skipped" : ""), alert: draft.skip };
}

// The note that replaces the staged list, or undefined while the list shows.
export function stagedNote(draft: CommitDraft, stagedTotal: number): string | undefined {
  if (draft.amend && draft.reword) return "Reword only · staged changes are not included";
  return stagedTotal === 0 ? "Nothing staged" : undefined;
}

export const signingDefaultLabel = (signing: SigningConfigDto) => `Follow Git configuration (signing is ${signing.gpgsign ? "on" : "off"})`;
export const willSign = (draft: CommitDraft, signing: SigningConfigDto) =>
  draft.signing === "on" || (draft.signing === "follow" && signing.gpgsign);

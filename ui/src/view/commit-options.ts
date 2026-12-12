import type { BranchDto, SigningConfigDto, TipCommitDto } from "../ipc/types";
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
// With "Warn before amending a commit that is already on the remote" off a published tip is still said to be on the remote, but
// without the force-push warning.
export function amendCard(tip: TipCommitDto, upstream: string | undefined, warn = true): AmendCard {
  const on = upstream ?? "its upstream";
  const note = tip.published
    ? warn
      ? `This commit is already on ${on}. Amending replaces it; pushing it afterwards needs a force push, which EvolGit never does without asking.`
      : `This commit is already on ${on}.`
    : upstream ? `Not on ${upstream}` : "No upstream configured";
  return { sha: shortSha(tip.sha), title: tip.subject, warning: tip.published && warn, note };
}

// `announcement` is what the live region says (nothing when the answer is followed by a commit); `submit` is set when the
// answer was a yes to "Commit without hooks…", which commits at once.
export interface SkipChange { draft: CommitDraft; announcement: string | undefined; submit: boolean }
const skipQuestion = "Skip hooks for this commit? This skips pre-commit and commit-msg hooks only.";
// Checking the box asks first (the "Confirm before skipping hooks" setting, on by default) unless it was already confirmed.
export function setSkip(draft: CommitDraft, enabled: boolean, confirmFirst = true): SkipChange {
  if (!enabled) return { draft: { ...draft, skip: false, confirming: "" }, announcement: "Pre-commit and commit-msg hooks will run.", submit: false };
  if (draft.skipConfirmed || !confirmFirst) return { draft: { ...draft, skip: true, confirming: "" }, announcement: "Pre-commit and commit-msg hooks will be skipped.", submit: false };
  return { draft: { ...draft, skip: true, confirming: "skip" }, announcement: skipQuestion, submit: false };
}
// "Commit without hooks…" after a failure asks the same question and leaves the box alone.
export function askWithoutHooks(draft: CommitDraft): SkipChange {
  return { draft: { ...draft, confirming: "commit" }, announcement: skipQuestion, submit: false };
}
export function resolveSkip(draft: CommitDraft, confirmed: boolean): SkipChange {
  const intent = draft.confirming;
  if (confirmed) {
    return {
      draft: { ...draft, skip: true, skipConfirmed: true, confirming: "" }, submit: intent === "commit",
      announcement: intent === "commit" ? undefined : "Pre-commit and commit-msg hooks will be skipped.",
    };
  }
  return {
    draft: { ...draft, skip: intent === "commit" ? draft.skip : false, confirming: "" }, submit: false,
    announcement: intent === "commit" ? undefined : "Pre-commit and commit-msg hooks will run.",
  };
}
// The help under the box shows only while hooks are skipped or the question is open; `rewrite` adds post-rewrite.
export function skipHelp(draft: CommitDraft): { text: string; rewrite: boolean } | undefined {
  return draft.skip || draft.confirming !== ""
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

// What the action cooldown is keyed by with the repository tab (the board's commitKey): an amend by the commit it replaces,
// a new commit by its branch.
export function writeTarget(draft: CommitDraft, branch: BranchDto): { object: string; action: "commit" | "amend" } {
  if (draft.amend) return { object: draft.amend.sha, action: "amend" };
  return { object: branch.head.kind === "named" ? branch.head.name : branch.head.kind, action: "commit" };
}

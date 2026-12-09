// One commit draft per open repository, in memory for the session only: nothing is written to disk (D14).
// The composer writes it, with the options of its Commit, Signing and Advanced groups; T13 owns the Settings.
export interface MessageDraft {
  subject: string;
  body: string;
  // Each "Name <email>".
  coAuthors: string[];
  // Text typed in the co-author field and not added yet.
  coAuthorInput: string;
}

// The board's "Follow Git configuration", "Sign this commit" and "Do not sign this commit".
export type SigningChoice = "follow" | "on" | "off";

export interface CommitDraft extends MessageDraft {
  // Amend previous commit: the tip being replaced, and the message typed before (restored when Amend is turned off).
  amend: { sha: string; stash: MessageDraft } | null;
  // Amend only: reword without the staged changes, and reset the author.
  reword: boolean;
  resetAuthor: boolean;
  // Skip pre-commit and commit-msg hooks; `confirming` names the inline question while it is open ("skip": the box was
  // checked; "commit": Commit without hooks… after a failure), `skipConfirmed` once answered yes.
  skip: boolean;
  skipConfirmed: boolean;
  confirming: "" | "skip" | "commit";
  signOff: boolean;
  signing: SigningChoice;
  allowEmpty: boolean;
  // The Advanced group is open.
  advanced: boolean;
}

export const emptyDraft = (): CommitDraft => ({
  subject: "", body: "", coAuthors: [], coAuthorInput: "", amend: null, reword: false, resetAuthor: false, skip: false,
  skipConfirmed: false, confirming: "", signOff: false, signing: "follow", allowEmpty: false, advanced: false,
});
const copy = (draft: CommitDraft): CommitDraft => ({
  ...draft, coAuthors: [...draft.coAuthors],
  amend: draft.amend && { ...draft.amend, stash: { ...draft.amend.stash, coAuthors: [...draft.amend.stash.coAuthors] } },
});

export function createDraftStore() {
  const drafts = new Map<string, CommitDraft>();
  return {
    get: (repositoryId: string): CommitDraft => copy(drafts.get(repositoryId) ?? emptyDraft()),
    set: (repositoryId: string, draft: CommitDraft): void => { drafts.set(repositoryId, copy(draft)); },
    clear: (repositoryId: string): void => { drafts.delete(repositoryId); },
  };
}
export type DraftStore = ReturnType<typeof createDraftStore>;

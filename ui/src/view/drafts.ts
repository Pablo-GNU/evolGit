// One commit draft per open repository, in memory for the session only: nothing is written to disk (D14).
// The composer writes it; T13 owns the remaining settings.
export interface CommitDraft {
  subject: string;
  body: string;
  // Each "Name <email>".
  coAuthors: string[];
  // Text typed in the co-author field and not added yet.
  coAuthorInput: string;
}

const empty = (): CommitDraft => ({ subject: "", body: "", coAuthors: [], coAuthorInput: "" });
const copy = (draft: CommitDraft): CommitDraft => ({ ...draft, coAuthors: [...draft.coAuthors] });

export function createDraftStore() {
  const drafts = new Map<string, CommitDraft>();
  return {
    get: (repositoryId: string): CommitDraft => copy(drafts.get(repositoryId) ?? empty()),
    set: (repositoryId: string, draft: CommitDraft): void => { drafts.set(repositoryId, copy(draft)); },
    clear: (repositoryId: string): void => { drafts.delete(repositoryId); },
  };
}
export type DraftStore = ReturnType<typeof createDraftStore>;

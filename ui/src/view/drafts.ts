// One commit draft per open repository, in memory for the session only: nothing is written to disk (D14).
// T9 extends the draft with the body and co-authors and is its writer; T13 owns the remaining settings.
export interface CommitDraft { subject: string }

export function createDraftStore() {
  const drafts = new Map<string, CommitDraft>();
  return {
    get: (repositoryId: string): CommitDraft => ({ ...(drafts.get(repositoryId) ?? { subject: "" }) }),
    set: (repositoryId: string, draft: CommitDraft): void => { drafts.set(repositoryId, { ...draft }); },
  };
}

import { expect, it } from "vitest";
import { createDraftStore, emptyDraft } from "./drafts";

it("starts empty, with every option at the board's default, and keeps one draft per repository in memory only", () => {
  const drafts = createDraftStore();
  expect(drafts.get("repo-1")).toEqual({
    subject: "", body: "", coAuthors: [], coAuthorInput: "", amend: null, reword: false, resetAuthor: false, skip: false,
    skipConfirmed: false, confirming: false, signOff: false, signing: "follow", allowEmpty: false, advanced: false,
  });
  drafts.set("repo-1", { ...emptyDraft(), subject: "Fix the parser", body: "Why.", coAuthors: ["Example User <a@b.c>"], coAuthorInput: "Bo", signOff: true });
  expect(drafts.get("repo-1")).toMatchObject({ subject: "Fix the parser", body: "Why.", coAuthors: ["Example User <a@b.c>"], coAuthorInput: "Bo", signOff: true });
  expect(drafts.get("repo-2")).toEqual(emptyDraft());
  expect(createDraftStore().get("repo-1")).toEqual(emptyDraft());
});

it("hands out copies: editing a read draft or the one that was set never changes the stored one", () => {
  const drafts = createDraftStore();
  const stash = { subject: "typed", body: "", coAuthors: ["Old <o@b.c>"], coAuthorInput: "" };
  const source = { ...emptyDraft(), coAuthors: ["Example User <a@b.c>"], amend: { sha: "abc", stash } };
  drafts.set("repo-1", source);
  source.coAuthors.push("Other <o@b.c>");
  stash.coAuthors.push("Late <l@b.c>");
  const read = drafts.get("repo-1");
  read.coAuthors.push("Third <t@b.c>");
  read.amend?.stash.coAuthors.push("Fourth <f@b.c>");
  expect(drafts.get("repo-1").coAuthors).toEqual(["Example User <a@b.c>"]);
  expect(drafts.get("repo-1").amend?.stash.coAuthors).toEqual(["Old <o@b.c>"]);
});

it("clears a repository's draft after its commit", () => {
  const drafts = createDraftStore();
  drafts.set("repo-1", { ...emptyDraft(), subject: "Fix", skip: true });
  drafts.set("repo-2", { ...emptyDraft(), subject: "Other" });
  drafts.clear("repo-1");
  expect(drafts.get("repo-1")).toEqual(emptyDraft());
  expect(drafts.get("repo-2").subject).toBe("Other");
});

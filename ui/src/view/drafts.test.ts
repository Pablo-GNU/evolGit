import { expect, it } from "vitest";
import { createDraftStore, emptyDraft } from "./drafts";

it("starts empty, with every option at the board's default, and keeps one draft per repository in memory only", () => {
  const drafts = createDraftStore();
  expect(drafts.get("repo-1")).toEqual({
    subject: "", body: "", coAuthors: [], coAuthorInput: "", amend: null, reword: false, resetAuthor: false, skip: false,
    skipConfirmed: false, confirming: "", signOff: false, signing: "follow", allowEmpty: false, advanced: false,
  });
  drafts.set("repo-1", { ...emptyDraft(), subject: "Fix the parser", body: "Why.", coAuthors: ["Example User <a@b.c>"], coAuthorInput: "Other", signOff: true });
  expect(drafts.get("repo-1")).toMatchObject({ subject: "Fix the parser", body: "Why.", coAuthors: ["Example User <a@b.c>"], coAuthorInput: "Other", signOff: true });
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

it("starts a new draft from the Commits settings: Signed-off-by and the Sign choice", () => {
  let defaults = { signOff: true, signing: "on" as const };
  const drafts = createDraftStore(() => defaults);
  expect(drafts.get("repo-1")).toMatchObject({ signOff: true, signing: "on" });
  expect(emptyDraft(defaults)).toMatchObject({ signOff: true, signing: "on" });
  // A draft that was saved keeps its own choices when the settings change later.
  drafts.set("repo-1", { ...drafts.get("repo-1"), subject: "Fix" });
  defaults = { signOff: false, signing: "off" } as never;
  expect(drafts.get("repo-1")).toMatchObject({ signOff: true, signing: "on" });
  // A repository with no draft, and one just cleared after its commit, follow the settings as they are now.
  expect(drafts.get("repo-2")).toMatchObject({ signOff: false, signing: "off" });
  drafts.clear("repo-1");
  expect(drafts.get("repo-1")).toMatchObject({ signOff: false, signing: "off" });
});

it("seeds a draft the first time its editor opens: a later change of the settings does not reach it, and a commit starts over", () => {
  let defaults = { signOff: true, signing: "on" as const };
  const drafts = createDraftStore(() => defaults);
  expect(drafts.has("repo-1")).toBe(false);
  drafts.seed("repo-1");
  expect(drafts.has("repo-1")).toBe(true);
  defaults = { signOff: false, signing: "off" } as never;
  expect(drafts.get("repo-1")).toMatchObject({ signOff: true, signing: "on", subject: "" });
  // Seeding an existing draft changes nothing.
  drafts.set("repo-1", { ...drafts.get("repo-1"), subject: "Fix" });
  drafts.seed("repo-1");
  expect(drafts.get("repo-1")).toMatchObject({ subject: "Fix", signOff: true, signing: "on" });
  // Another repository seeds from the settings as they are now; after its commit the draft is gone and the next opening seeds again.
  drafts.seed("repo-2");
  expect(drafts.get("repo-2")).toMatchObject({ signOff: false, signing: "off" });
  drafts.clear("repo-1");
  expect(drafts.has("repo-1")).toBe(false);
  drafts.seed("repo-1");
  expect(drafts.get("repo-1")).toMatchObject({ signOff: false, signing: "off" });
});

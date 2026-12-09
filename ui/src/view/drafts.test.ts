import { expect, it } from "vitest";
import { createDraftStore } from "./drafts";

const empty = { subject: "", body: "", coAuthors: [], coAuthorInput: "" };

it("starts empty and keeps one draft per repository, in memory only", () => {
  const drafts = createDraftStore();
  expect(drafts.get("repo-1")).toEqual(empty);
  drafts.set("repo-1", { ...empty, subject: "Fix the parser", body: "Why.", coAuthors: ["Example User <a@b.c>"], coAuthorInput: "Bo" });
  expect(drafts.get("repo-1")).toEqual({ subject: "Fix the parser", body: "Why.", coAuthors: ["Example User <a@b.c>"], coAuthorInput: "Bo" });
  expect(drafts.get("repo-2")).toEqual(empty);
  expect(createDraftStore().get("repo-1")).toEqual(empty);
});

it("hands out copies: editing a read draft or the one that was set never changes the stored one", () => {
  const drafts = createDraftStore();
  const source = { ...empty, coAuthors: ["Example User <a@b.c>"] };
  drafts.set("repo-1", source);
  source.coAuthors.push("Other <o@b.c>");
  drafts.get("repo-1").coAuthors.push("Third <t@b.c>");
  expect(drafts.get("repo-1").coAuthors).toEqual(["Example User <a@b.c>"]);
});

it("clears a repository's draft after its commit", () => {
  const drafts = createDraftStore();
  drafts.set("repo-1", { ...empty, subject: "Fix" });
  drafts.set("repo-2", { ...empty, subject: "Other" });
  drafts.clear("repo-1");
  expect(drafts.get("repo-1")).toEqual(empty);
  expect(drafts.get("repo-2").subject).toBe("Other");
});

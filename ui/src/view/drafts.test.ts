import { expect, it } from "vitest";
import { createDraftStore } from "./drafts";

it("starts empty and keeps one draft per repository, in memory only", () => {
  const drafts = createDraftStore();
  expect(drafts.get("repo-1")).toEqual({ subject: "" });
  drafts.set("repo-1", { subject: "Fix the parser" });
  expect(drafts.get("repo-1")).toEqual({ subject: "Fix the parser" });
  expect(drafts.get("repo-2")).toEqual({ subject: "" });
  expect(createDraftStore().get("repo-1")).toEqual({ subject: "" });
});

import { expect, it } from "vitest";
import { closeCopy, closedMessage, hasDraft } from "./close-dialog";

// The board's #close-repository-copy: "Nothing is deleted from disk." first, then the changed files, the paused
// merge and the draft line, each only when it applies (design/evolgit-desktop/01-workbench.html, T13).
it("titles the confirmation with the tab's name and keeps the disk line first", () => {
  const view = closeCopy({ name: "evolgit", draft: false });
  expect(view.title).toBe("Close evolgit?");
  expect(view.lines).toEqual([{ id: "close-repository-disk", text: "Nothing is deleted from disk." }]);
});

it("says how many changed files stay as they are, and nothing when nothing changed", () => {
  expect(closeCopy({ name: "r", changed: 3, draft: false }).lines).toContainEqual({
    id: "close-repository-files", text: "3 changed files stay as they are.",
  });
  expect(closeCopy({ name: "r", changed: 1, draft: false }).lines).toContainEqual({
    id: "close-repository-files", text: "1 changed file stays as it is.",
  });
  const none = closeCopy({ name: "r", changed: 0, draft: false }).lines.map((line) => line.id);
  expect(none).not.toContain("close-repository-files");
  expect(closeCopy({ name: "r", draft: false }).lines.map((line) => line.id)).not.toContain("close-repository-files");
});

it("names the branch whose merge stays paused, and says nothing when there is none", () => {
  expect(closeCopy({ name: "r", merge: "hotfix/session-timeout", draft: false }).lines).toContainEqual({
    id: "close-repository-merge", text: "The merge in hotfix/session-timeout stays paused.",
  });
  expect(closeCopy({ name: "r", draft: false }).lines.map((line) => line.id)).not.toContain("close-repository-merge");
});

it("warns about the unsaved commit message only for a tab with a draft, after every other line", () => {
  const all = closeCopy({ name: "r", changed: 2, merge: "topic", draft: true });
  expect(all.lines.map((line) => line.id)).toEqual([
    "close-repository-disk", "close-repository-files", "close-repository-merge", "close-repository-draft",
  ]);
  expect(all.lines.at(-1)).toEqual({ id: "close-repository-draft", text: "Its unsaved commit message will be lost." });
  expect(closeCopy({ name: "r", draft: false }).lines.map((line) => line.id)).not.toContain("close-repository-draft");
});

// The board counts a draft by its message; an empty or whitespace-only subject and body is no draft at all.
it("counts a draft only when the message has something in it", () => {
  expect(hasDraft({ subject: "Fix the parser", body: "" })).toBe(true);
  expect(hasDraft({ subject: "", body: "Why it changed." })).toBe(true);
  expect(hasDraft({ subject: "  ", body: "\n" })).toBe(false);
  expect(hasDraft({ subject: "", body: "" })).toBe(false);
});

it("announces a closed tab with what stayed untouched", () => {
  expect(closedMessage("main")).toBe("main tab closed · Nothing deleted from disk");
});

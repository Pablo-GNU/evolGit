import { expect, it } from "vitest";
import contextFixture from "../../../src-tauri/tests/fixtures/ipc/commit-context.json";
import statusFixture from "../../../src-tauri/tests/fixtures/ipc/status.json";
import { parseCommitContextDto, parseWorktreeStatusDto } from "../ipc/guards";
import type { WorktreeStatusDto } from "../ipc/types";
import { commitContextErrorBanner, commitsModel, draftSummary, isCommitShortcut, stagedLabel, workingTreeSummary } from "./commits";
import { locationBanners } from "./messages";

const status = parseWorktreeStatusDto(statusFixture);
const [threeStaged, nothingStaged] = Array.from(contextFixture, parseCommitContextDto);
if (!threeStaged || !nothingStaged) throw new Error("fixture commit-context.json needs two entries");
const path = (display: string) => ({ display, raw: btoa(display) });
const withGroups = (groups: Partial<WorktreeStatusDto["groups"]>): WorktreeStatusDto => ({
  ...status, groups: { staged: [], unstaged: [], untracked: [], conflicted: [], ...groups },
});

it("summarises the Working tree row as the board does: changed files and fully staged files", () => {
  // renamed file.txt is staged AND modified again (not fully staged); new file.txt is untracked; tracked.txt conflicts.
  expect(workingTreeSummary(status)).toBe("3 changed files · 0 fully staged files");
  expect(workingTreeSummary(withGroups({ staged: [{ path: path("a.txt"), kind: "added" }] })))
    .toBe("1 changed file · 1 fully staged file");
  expect(workingTreeSummary(withGroups({
    staged: [{ path: path("a.txt"), kind: "modified" }, { path: path("b.txt"), kind: "modified" }],
    unstaged: [{ path: path("b.txt"), kind: "modified" }],
    untracked: [path("c.txt")],
  }))).toBe("3 changed files · 1 fully staged file");
  expect(workingTreeSummary(withGroups({}))).toBe("No local changes");
});

it("says how many files are staged, with an icon that is not the only signal", () => {
  expect(stagedLabel(3)).toEqual({ text: "3 files staged", icon: "check" });
  expect(stagedLabel(1)).toEqual({ text: "1 file staged", icon: "check" });
  expect(stagedLabel(0)).toEqual({ text: "Nothing staged", icon: "info" });
});

it("shows the draft subject on one line, or 'No message yet' as a muted placeholder", () => {
  expect(draftSummary("")).toEqual({ text: "No message yet", title: "", placeholder: true });
  expect(draftSummary("  \t ")).toEqual({ text: "No message yet", title: "", placeholder: true });
  expect(draftSummary("  Fix the parser ")).toEqual({ text: "Fix the parser", title: "Fix the parser", placeholder: false });
});

it("builds the Commits column from the status, the commit context and the draft", () => {
  expect(commitsModel({ draftSubject: "" })).toEqual({ summary: undefined, trigger: undefined });
  // The summary needs only the status; the trigger waits for the context so the count is never invented.
  expect(commitsModel({ status, draftSubject: "x" })).toEqual({ summary: workingTreeSummary(status), trigger: undefined });
  expect(commitsModel({ status, context: threeStaged, draftSubject: "" }).trigger).toEqual({
    staged: { text: "3 files staged", icon: "check" },
    draft: { text: "No message yet", title: "", placeholder: true },
  });
  expect(commitsModel({ status, context: nothingStaged, draftSubject: "Fix" }).trigger).toEqual({
    staged: { text: "Nothing staged", icon: "info" },
    draft: { text: "Fix", title: "Fix", placeholder: false },
  });
});

it("recognises Ctrl+Enter alone as the commit shortcut", () => {
  const key = (init: Partial<Parameters<typeof isCommitShortcut>[0]>) =>
    isCommitShortcut({ key: "Enter", ctrlKey: true, altKey: false, metaKey: false, shiftKey: false, isComposing: false, ...init });
  expect(key({})).toBe(true);
  expect(key({ ctrlKey: false })).toBe(false);
  expect(key({ shiftKey: true })).toBe(false);
  expect(key({ altKey: true })).toBe(false);
  expect(key({ metaKey: true })).toBe(false);
  expect(key({ isComposing: true })).toBe(false);
  expect(key({ key: "Return" })).toBe(false);
});

it("keeps wsl_commit_unavailable silent while the location note already explains it, and shows every other error", () => {
  const unavailable = { code: "wsl_commit_unavailable", message: "m" } as const;
  const notes = locationBanners([{ code: "wsl_unc_path", distro: "Ubuntu-24.04" }], { kind: "native" }, []);
  expect(notes).toHaveLength(1);
  expect(commitContextErrorBanner(unavailable, notes)).toBe(false);
  // Without a note nothing else says why the trigger is missing, so the real message shows.
  expect(commitContextErrorBanner(unavailable, [])).toBe(true);
  expect(commitContextErrorBanner({ code: "worktree_missing", message: "m" }, notes)).toBe(true);
  expect(commitContextErrorBanner({ code: "agent_failed", message: "m" }, [])).toBe(true);
});

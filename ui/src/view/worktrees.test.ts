import { expect, it } from "vitest";
import worktrees from "../../../src-tauri/tests/fixtures/ipc/worktrees.json";
import { parseWorktreeDto } from "../ipc/guards";
import { directoryName, initialSelection, worktreeItems } from "./worktrees";

const all = Array.from(worktrees, parseWorktreeDto);
const byDisplay = (display: string) => {
  const item = worktreeItems(all, undefined).find((row) => row.pathDisplay === display);
  if (!item) throw new Error(`missing ${display}`);
  return item;
};
const ids = (display: string) => byDisplay(display).badges.map((badge) => badge.id);

it("titles rows by branch short name, detached oid or directory name", () => {
  expect(worktreeItems(all, undefined).map((row) => row.title)).toEqual([
    "main", "topic", "detached 0123456", "locked", "missing", "detached 0123456", "bare",
  ]);
});

it("always states kind and state as text badges", () => {
  expect(byDisplay("/repo/main").badges).toEqual([
    { id: "primary", label: "Primary", description: "Primary worktree" },
  ]);
  expect(ids("/repo/topic")).toEqual(["linked"]);
  expect(ids("/repo/detached")).toEqual(["linked", "detached"]);
  expect(byDisplay("/repo/locked").badges.at(-1)).toEqual({
    id: "locked", label: "Locked", description: "Locked: portable drive",
  });
  expect(ids("/repo/missing")).toEqual(["linked", "prunable", "missing"]);
  expect(byDisplay("/repo/missing").badges.at(-1)?.label).toBe("Missing on disk");
  expect(byDisplay("/repo/missing").badges.find((badge) => badge.id === "prunable")?.description)
    .toBe("Prunable: Git can remove this stale worktree record");
  expect(ids("/repo/bare")).toEqual(["bare"]);
});

it("marks only the selected raw key and keeps non-UTF-8 paths selectable by raw", () => {
  const raw = all[5]?.path.raw ?? "";
  const rows = worktreeItems(all, raw);
  expect(rows.filter((row) => row.selected).map((row) => row.key)).toEqual([raw]);
  expect(rows[5]?.pathDisplay).toContain("\uFFFD");
  expect(worktreeItems(all, undefined).some((row) => row.selected)).toBe(false);
});

it("derives directory names from POSIX and Windows paths", () => {
  expect(directoryName("/repo/bare/")).toBe("bare");
  expect(directoryName("C:\\work\\my repo")).toBe("my repo");
  expect(directoryName("//wsl.localhost/Debian/repo/topic")).toBe("topic");
  expect(directoryName("/")).toBe("/");
});

it("selects the opened root, else the first non-bare worktree, else the first", () => {
  expect(initialSelection(all)).toBe(all[0]?.path.raw);
  const unmarked = all.map((worktree) => ({ ...worktree, isSelectedRoot: false }));
  expect(initialSelection(unmarked.slice().reverse())).toBe(all[5]?.path.raw);
  expect(initialSelection(unmarked.slice(-1))).toBe(all[6]?.path.raw);
  expect(initialSelection([])).toBeUndefined();
});
